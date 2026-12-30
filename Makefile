.PHONY: check test build install-local clean

check:
	cargo fmt --all -- --check
	cargo clippy --all-targets --all-features -- -D warnings

test:
	cargo test --locked

build:
	cargo build --release --locked

install-local:
	cargo install --path . --locked --force

clean:
	cargo clean

