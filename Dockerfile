# syntax=docker/dockerfile:1
#
# The REST API server `gomoku-api`.
#
# Build:   docker build -t gomoku-api-rust .
# With its commit, which the server tells its clients:
#          docker build --build-arg REVISION="$(git rev-parse HEAD)" -t gomoku-api-rust .
# Run:     docker run --rm -p 127.0.0.1:8000:8000 gomoku-api-rust
#
# Behind a proxy that intercepts TLS, pass its CA certificate to the build:
#   docker build --secret id=extra_ca,src=/path/to/ca.pem -t gomoku-api-rust .

# The version in rust-toolchain.toml; CI compares them. Both stages are
# Debian trixie, because the binary links to the C library it is built with.
FROM rust:1.100.1-slim-trixie AS builder
WORKDIR /src
COPY . .
# The image has this toolchain already; without the file rustup does not
# download the components for development.
RUN rm rust-toolchain.toml
# The cache of target/ is shared by all checkouts, and cargo goes by the times
# of files: without `touch` it takes files older than the last build for built.
# `locked`: a build at the same time must not come between touch and cp.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target,sharing=locked \
    --mount=type=secret,id=extra_ca,required=false \
    if [ -f /run/secrets/extra_ca ]; then export CARGO_HTTP_CAINFO=/run/secrets/extra_ca; fi; \
    find crates Cargo.toml Cargo.lock -type f -exec touch {} + \
    && cargo build --release --locked -p gomoku-api \
    && cp target/release/gomoku-api /usr/local/bin/gomoku-api

FROM debian:trixie-slim
ARG VERSION=dev
ARG REVISION=unknown
LABEL org.opencontainers.image.title="gomoku-api-rust" \
      org.opencontainers.image.source="https://github.com/dominik-skorka/gomoku-rs" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.revision="${REVISION}"

RUN useradd --uid 1000 --user-group --no-create-home --shell /usr/sbin/nologin app

COPY --from=builder /usr/local/bin/gomoku-api /usr/local/bin/gomoku-api
# Mount another file over it to change the settings of the brains; the [api]
# section also reads environment variables (README.md, "Docker").
COPY gomoku.toml /etc/gomoku/gomoku.toml
ENV GOMOKU_CONFIG=/etc/gomoku/gomoku.toml \
    GOMOKU_BUILD_REVISION=${REVISION}

USER app
EXPOSE 8000

# The image has no curl; bash opens the connection itself. The checks count
# for rate_limit_default, and a server that answers 429 is healthy too.
HEALTHCHECK --interval=15s --timeout=3s --start-period=5s --start-interval=1s --retries=3 \
    CMD ["bash", "-c", "exec 3<>/dev/tcp/127.0.0.1/8000 && printf 'GET /healthz HTTP/1.1\\r\\nHost: localhost\\r\\nConnection: close\\r\\n\\r\\n' >&3 && head -n 1 <&3 | grep -qE ' (200|429) '"]

# In exec form, so that the server gets the stop signal.
CMD ["gomoku-api", "--host", "0.0.0.0", "--port", "8000"]
