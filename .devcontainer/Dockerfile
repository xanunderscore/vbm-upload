FROM rust:latest

RUN cargo install sqlx-cli watchexec-cli && rm -rf /usr/local/cargo/registry
RUN apt update && apt -y install postgresql-client
RUN rustup component add rustfmt rust-analyzer rust-src
