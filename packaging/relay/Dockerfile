# The Farloop relay as a small container.
#
#   docker build -f packaging/relay/Dockerfile -t farloop-relay .
#   docker run -p 8787:8787 -v farloop-relay-data:/data farloop-relay
#
# It speaks plain WebSocket on port 8787. Put it behind something that terminates TLS, so
# that devices reach it at a wss:// address. See src/main.rs for the push settings.
FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates crates
RUN cargo build --release --locked -p farloop-relay

FROM alpine:3
RUN apk add --no-cache ca-certificates su-exec && adduser -D -H relay && mkdir /data && chown relay /data
COPY --from=build /src/target/release/farloop-relay /usr/local/bin/farloop-relay
COPY --chmod=755 packaging/relay/start.sh /usr/local/bin/start-relay
ENV FARLOOP_RELAY_ADDR=0.0.0.0:8787 FARLOOP_RELAY_STATE=/data/push.json
EXPOSE 8787
VOLUME /data
# start-relay hands /data to the user `relay`, then runs the command as that user.
ENTRYPOINT ["start-relay"]
CMD ["farloop-relay"]
