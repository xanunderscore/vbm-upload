FROM rust:latest

RUN cargo install sqlx-cli watchexec-cli cargo-udeps && rm -rf /usr/local/cargo/registry
RUN apt update && apt -y install postgresql-client pipx
RUN rustup component add rustfmt rust-analyzer rust-src
RUN pipx install --global git+https://github.com/Jwrede/compose-inline
