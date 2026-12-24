//! Binary `gomoku-api`: serves the REST API until Ctrl-C or SIGTERM.

use std::env;
use std::error::Error;
use std::net::{IpAddr, SocketAddr};
use std::num::NonZeroUsize;
use std::thread;

use axum::Router;
use clap::Parser;
use gomoku_core::settings::{Settings, SettingsError, env_name};
use tokio::net::TcpListener;
use tokio::runtime::Runtime;
use tokio::sync::watch;

/// REST API of the Gomoku engine.
///
/// Settings come from gomoku.toml, found like the gomoku command finds it:
/// the file named by `GOMOKU_CONFIG`, or the first one in the current
/// directory or a parent. Environment variables such as
/// `GOMOKU_API__RATE_LIMIT_COMPUTE` override its [api] section.
#[derive(Debug, Parser)]
#[command(name = "gomoku-api", version)]
struct Args {
    /// Address to listen on
    #[arg(long, default_value = "127.0.0.1")]
    host: IpAddr,
    /// Port to listen on (0: any free port)
    #[arg(long, default_value_t = 8000)]
    port: u16,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    let mut settings = Settings::load()?;
    settings.api = settings.api.with_env(variable)?;
    let cores = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
    let revision = variable("GOMOKU_BUILD_REVISION");
    let app = gomoku_api::router(settings, cores, revision.as_deref()).map_err(name_variable)?;
    let runtime = Runtime::new()?;
    let served = runtime.block_on(serve(&args, app));
    // Searches whose client went away are not worth waiting for.
    runtime.shutdown_background();
    Ok(served?)
}

/// The value of an environment variable. One that is not Unicode is no valid
/// setting; replacement characters keep it so.
fn variable(name: &str) -> Option<String> {
    env::var_os(name).map(|value| value.to_string_lossy().into_owned())
}

/// Names the environment variable in an error in a setting that comes from
/// one.
fn name_variable(error: SettingsError) -> SettingsError {
    match error {
        SettingsError::Invalid { field, reason } => {
            let name = env_name(&field);
            let field = if variable(&name).is_some() {
                name
            } else {
                field
            };
            SettingsError::Invalid { field, reason }
        }
        other => other,
    }
}

async fn serve(args: &Args, app: Router) -> std::io::Result<()> {
    // Before the address is printed, so that a signal sent after it is seen.
    let mut signals = stop_signals()?;
    let listener = TcpListener::bind((args.host, args.port)).await?;
    println!("Listening on http://{}", listener.local_addr()?);

    let mut first = signals.clone();
    let app = app.into_make_service_with_connect_info::<SocketAddr>();
    let server = axum::serve(listener, app)
        .with_graceful_shutdown(async move { stopped(&mut first, 1).await });
    tokio::select! {
        result = server => result,
        // A second signal does not wait for running requests.
        () = stopped(&mut signals, 2) => Ok(()),
    }
}

/// Waits for the `count`-th stop signal.
async fn stopped(signals: &mut watch::Receiver<u32>, count: u32) {
    if signals.wait_for(|&seen| seen >= count).await.is_err() {
        // No more signals can come.
        std::future::pending::<()>().await;
    }
}

/// Counts Ctrl-C and SIGTERM (elsewhere than on Unix only Ctrl-C).
fn stop_signals() -> std::io::Result<watch::Receiver<u32>> {
    let (count, signals) = watch::channel(0);
    #[cfg(unix)]
    let (mut interrupt, mut terminate) = {
        use tokio::signal::unix::{SignalKind, signal};
        (
            signal(SignalKind::interrupt())?,
            signal(SignalKind::terminate())?,
        )
    };
    tokio::spawn(async move {
        loop {
            #[cfg(unix)]
            tokio::select! {
                _ = interrupt.recv() => {}
                _ = terminate.recv() => {}
            }
            #[cfg(not(unix))]
            if tokio::signal::ctrl_c().await.is_err() {
                return;
            }
            count.send_modify(|seen| *seen += 1);
        }
    });
    Ok(signals)
}
