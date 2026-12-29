# The Loomis server. Brings the database up to date, then serves on port 8080.
FROM rust:1.100.1-slim-trixie AS build
WORKDIR /src
COPY . .
ENV SQLX_OFFLINE=true
RUN cargo build --release --locked -p server

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && apt-get dist-clean
COPY --from=build /src/target/release/loomis-server /usr/local/bin/loomis-server
# For a volume with people's files, used when LOOMIS_FILES_DIR=/files: a new named volume takes over
# its owner.
RUN install -d -o nobody -g nogroup -m 750 /files
USER nobody
ENV LOOMIS_LISTEN=0.0.0.0:8080
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --start-interval=2s \
    CMD curl -fsS -o /dev/null http://127.0.0.1:8080/healthz
CMD ["sh", "-c", "loomis-server migrate && exec loomis-server"]
