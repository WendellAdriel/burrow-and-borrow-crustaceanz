CARGO ?= cargo

.PHONY: protocol-sync fmt fmt-check lint test audit deny build check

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

PROTOCOL_SOURCE ?= ../burrow-and-borrow/protocol

# Copies the shared protocol from a sibling checkout of the client repo. Never edit protocol/ by hand.
protocol-sync:
	@test -f $(PROTOCOL_SOURCE)/PROTOCOL.md || { echo "protocol-sync: $(PROTOCOL_SOURCE) not found, clone WendellAdriel/burrow-and-borrow next to this repo"; exit 1; }
	rm -rf protocol/vectors protocol/maps protocol/map.json
	mkdir -p protocol
	cp -R $(PROTOCOL_SOURCE)/PROTOCOL.md $(PROTOCOL_SOURCE)/maps $(PROTOCOL_SOURCE)/tags.json $(PROTOCOL_SOURCE)/vectors protocol/
