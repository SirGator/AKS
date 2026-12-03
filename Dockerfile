FROM rust:1-bookworm AS build
WORKDIR /src
COPY . .
RUN cargo build --locked --release -p aks-server
FROM debian:bookworm-slim
RUN groupadd -r aks && useradd -r -g aks aks && mkdir /data && chown aks:aks /data
COPY --from=build /src/target/release/aks-server /usr/local/bin/aks-server
USER aks
WORKDIR /data
ENV AKS_DB=/data/aks.sqlite3 AKS_BIND=0.0.0.0:8080 AKS_ALLOW_REMOTE=1
EXPOSE 8080
ENTRYPOINT ["/usr/local/bin/aks-server"]
