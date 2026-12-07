FROM rust:latest

RUN cargo install watchexec-cli sqlx-cli
RUN apt update && apt -y install postgresql-client
RUN rustup component add rustfmt rust-analyzer rust-src
