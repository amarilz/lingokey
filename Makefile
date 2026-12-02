.DEFAULT_GOAL := release

BINARY := lingokey
HOST_TARGET := $(shell rustc -vV | sed -n 's/^host: //p')

TARGETS := x86_64-apple-darwin aarch64-apple-darwin
release_x86_64-apple-darwin := macos-x86_64
release_aarch64-apple-darwin := macos-aarch64
CARGO_TARGET_DIR ?= target
export CARGO_TARGET_DIR

.PHONY: sync-version release release-all
sync-version:
	@set -eu; \
	version=$$(cat VERSION); \
	if ! printf '%s\n' "$$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$$'; then \
		printf '%s\n' 'VERSION must contain a semantic version.' >&2; \
		exit 1; \
	fi; \
	tmp=$$(mktemp Cargo.toml.XXXXXX); \
	trap 'rm -f "$$tmp"' EXIT; \
	sed "s/^version = \"[^\"]*\"$$/version = \"$$version\"/" Cargo.toml > "$$tmp"; \
	if ! cmp -s Cargo.toml "$$tmp"; then chmod 644 "$$tmp" && mv "$$tmp" Cargo.toml; fi; \
	cargo update --workspace

release: release-$(HOST_TARGET)

release-all: $(addprefix release-,$(TARGETS))

.PHONY: $(addprefix release-,$(TARGETS))
$(addprefix release-,$(TARGETS)): release-%:
	cargo build --locked --release --target $*
	mkdir -p dist
	tar -czf dist/$(BINARY)-$(release_$*).tar.gz README.md LICENSE config.toml hammerspoon.lua \
		-C "$(CARGO_TARGET_DIR)/$*/release" $(BINARY)
