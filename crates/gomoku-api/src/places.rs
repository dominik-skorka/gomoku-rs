//! Who may search: the places for searches and each client's share of them.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use tokio::sync::{OwnedSemaphorePermit, Semaphore};

use crate::error::ApiError;
use crate::rate_limit::Client;

/// How much longer than the time limit a request waits for a place.
const WAIT_MARGIN: Duration = Duration::from_secs(1);

/// The places for searches.
#[derive(Debug)]
pub struct Places {
    /// One permit per search that may run at the same time.
    all: Arc<Semaphore>,
    /// How many of them one client may have.
    per_client: usize,
    /// The clients that search or wait.
    clients: Mutex<HashMap<Client, Share>>,
}

/// The places of one client.
#[derive(Debug)]
struct Share {
    places: Arc<Semaphore>,
    /// Requests that search or wait. The last one removes the share.
    requests: usize,
}

/// A place for one search, until it is dropped.
#[derive(Debug)]
pub struct Place {
    _of_all: OwnedSemaphorePermit,
    _of_client: OwnedSemaphorePermit,
    _request: RequestOfClient,
}

/// Counts one request in the share of its client.
#[derive(Debug)]
struct RequestOfClient {
    places: Arc<Places>,
    client: Client,
}

impl Places {
    /// `all` places, of which one client may have `per_client`, by default
    /// half of them, but at least one.
    pub fn new(all: NonZeroUsize, per_client: Option<NonZeroUsize>) -> Self {
        let most = |places: usize| places.min(Semaphore::MAX_PERMITS);
        let per_client = per_client.map_or((all.get() / 2).max(1), NonZeroUsize::get);
        Self {
            all: Arc::new(Semaphore::new(most(all.get()))),
            per_client: most(per_client),
            clients: Mutex::default(),
        }
    }

    /// A place for a search of `client`. It waits for the client's own earlier
    /// searches first and only then for a place, so that one client never has
    /// more than its share of those that wait there.
    ///
    /// A search ends a little after `time_limit_s`, so one that runs now has
    /// made room before the wait ends (0: no limit, wait as long as it takes).
    ///
    /// # Errors
    ///
    /// [`ApiError::ServerBusy`] when no place got free in time. Not a 503,
    /// after which a proxy would take the whole server for broken.
    pub async fn take(
        self: Arc<Self>,
        client: Client,
        time_limit_s: f64,
    ) -> Result<Place, ApiError> {
        let place = self.wait(client);
        if time_limit_s > 0.0 {
            let wait = Duration::from_secs_f64(time_limit_s) + WAIT_MARGIN;
            tokio::time::timeout(wait, place)
                .await
                .map_err(|_| ApiError::ServerBusy)
        } else {
            Ok(place.await)
        }
    }

    async fn wait(self: Arc<Self>, client: Client) -> Place {
        let all = Arc::clone(&self.all);
        let (request, of_client) = self.join(client);
        let of_client = permit(of_client).await;
        Place {
            _of_all: permit(all).await,
            _of_client: of_client,
            _request: request,
        }
    }

    /// Counts a request of `client` and gives the client's places.
    fn join(self: Arc<Self>, client: Client) -> (RequestOfClient, Arc<Semaphore>) {
        let mut clients = self.clients();
        let share = clients.entry(client).or_insert_with(|| Share {
            places: Arc::new(Semaphore::new(self.per_client)),
            requests: 0,
        });
        share.requests += 1;
        let places = Arc::clone(&share.places);
        drop(clients);
        let request = RequestOfClient {
            places: self,
            client,
        };
        (request, places)
    }

    /// The map stays usable if a thread panicked: every change of it is a
    /// single step.
    fn clients(&self) -> MutexGuard<'_, HashMap<Client, Share>> {
        self.clients.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

async fn permit(places: Arc<Semaphore>) -> OwnedSemaphorePermit {
    places
        .acquire_owned()
        .await
        .expect("the semaphore is never closed")
}

impl Drop for RequestOfClient {
    fn drop(&mut self) {
        let mut clients = self.places.clients();
        if let Some(share) = clients.get_mut(&self.client) {
            share.requests -= 1;
            if share.requests == 0 {
                clients.remove(&self.client);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use super::*;

    fn places(all: usize, per_client: usize) -> Arc<Places> {
        let all = NonZeroUsize::new(all).unwrap();
        Arc::new(Places::new(all, NonZeroUsize::new(per_client)))
    }

    fn client(last: u8) -> Client {
        Client::at([192, 0, 2, last])
    }

    /// The place, if there is one without waiting.
    fn now(places: &Arc<Places>, client: Client) -> Option<Place> {
        let place = pin!(Arc::clone(places).wait(client));
        match place.poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(place) => Some(place),
            Poll::Pending => None,
        }
    }

    #[test]
    fn a_client_gets_half_of_the_places_by_default() {
        for (all, share) in [(1, 1), (2, 1), (3, 1), (4, 2), (9, 4)] {
            assert_eq!(places(all, 0).per_client, share, "{all}");
        }
        assert_eq!(places(4, 3).per_client, 3);
        assert_eq!(
            places(usize::MAX, usize::MAX).per_client,
            Semaphore::MAX_PERMITS
        );
    }

    #[test]
    fn a_client_has_no_more_than_its_share() {
        let places = places(4, 2);
        let first = now(&places, client(1)).unwrap();
        let _second = now(&places, client(1)).unwrap();
        assert!(now(&places, client(1)).is_none());
        let _other = now(&places, client(2)).unwrap();
        drop(first);
        assert!(now(&places, client(1)).is_some());
    }

    /// Even with one place another client is next, however many requests of
    /// the first one wait.
    #[test]
    fn a_client_waits_for_itself_before_it_stands_in_line() {
        let places = places(1, 1);
        let mut context = Context::from_waker(Waker::noop());
        let running = now(&places, client(1)).unwrap();
        let mut second = pin!(Arc::clone(&places).wait(client(1)));
        assert!(second.as_mut().poll(&mut context).is_pending());
        let mut other = pin!(Arc::clone(&places).wait(client(2)));
        assert!(other.as_mut().poll(&mut context).is_pending());
        drop(running);
        assert!(second.as_mut().poll(&mut context).is_pending());
        let Poll::Ready(others) = other.as_mut().poll(&mut context) else {
            panic!("the other client is next");
        };
        assert!(second.as_mut().poll(&mut context).is_pending());
        drop(others);
        assert!(second.as_mut().poll(&mut context).is_ready());
    }

    #[test]
    fn nothing_is_kept_of_a_client_that_left() {
        let places = places(1, 1);
        let running = now(&places, client(1)).unwrap();
        // One that waits for its own search and one that waits for a place.
        assert!(now(&places, client(1)).is_none());
        assert!(now(&places, client(2)).is_none());
        assert_eq!(places.clients().len(), 1);
        drop(running);
        assert!(places.clients().is_empty());
        assert_eq!(places.all.available_permits(), 1);
    }
}
