# The Marsmelo relay: a small forwarder for end-to-end encrypted phone <-> Mac
# messages, plus the phone web app. See docs/REMOTE.md.
#
#   docker build -t marsmelo-relay .
#   docker run -p 8787:8787 marsmelo-relay
FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p mm-relay

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --no-create-home relay
COPY --from=build /src/target/release/marsmelo-relay /usr/local/bin/marsmelo-relay
USER relay
ENV BIND=0.0.0.0 PORT=8787
EXPOSE 8787
# Optional Google sign-in: -e GOOGLE_CLIENT_ID=... -e RELAY_SECRET=$(openssl rand -hex 32)
CMD ["marsmelo-relay"]
