FROM oven/bun:1.4.3 AS web
WORKDIR /web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

FROM rust:1-bookworm AS server
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p akaito-server

FROM debian:bookworm-slim
# The coordinator checks provider certificates against the system's roots.
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates \
    && rm -rf /var/lib/apt/lists/*
# A fixed ID, so that a mounted /data can be given to it.
RUN groupadd --gid 1000 akaito \
    && useradd --uid 1000 --gid akaito --no-create-home --home-dir /nonexistent akaito \
    && install -d -o akaito -g akaito -m 0700 /data
COPY --from=server /src/target/release/akaito-server /usr/local/bin/
COPY --from=web /web/dist /srv/web
COPY LICENSE /usr/share/doc/akaito/
USER akaito
ENV AKAITO_BIND=0.0.0.0:3210 AKAITO_DATA_DIR=/data AKAITO_WEB_DIR=/srv/web
VOLUME ["/data"]
EXPOSE 3210
CMD ["akaito-server"]
