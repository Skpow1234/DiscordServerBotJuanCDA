# Podman image for the Discord bot. SQLite is compiled into the binary.
#   podman build -t discord-server-bot -f Containerfile .
#   podman run -d --name discord-bot --restart=always --env-file .env -v discord-bot-data:/data discord-server-bot
FROM docker.io/library/rust:1-bookworm AS build

WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
RUN cargo build --release

FROM docker.io/library/debian:bookworm-slim

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates libgcc-s1 \
    && rm -rf /var/lib/apt/lists/*

COPY --from=build /src/target/release/discord-server-bot /usr/local/bin/discord-server-bot

RUN mkdir -p /data
ENV DB_PATH=/data/guild_data.sqlite3

CMD ["discord-server-bot"]
