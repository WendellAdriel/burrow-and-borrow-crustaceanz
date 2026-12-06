CARGO ?= cargo

.PHONY: fmt fmt-check lint test audit deny build check

fmt:
	$(CARGO) fmt

fmt-check:
	$(CARGO) fmt --check

lint:
	$(CARGO) clippy --all-targets --locked -- -D warnings

test:
	$(CARGO) test --locked

audit:
	$(CARGO) audit

deny:
	$(CARGO) deny check

build:
	$(CARGO) build --release --locked

check: fmt-check lint test audit deny
