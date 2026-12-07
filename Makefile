.DEFAULT_GOAL := help

GUILE ?= guile

# Installation layout: the binaries look for their data in
# ../share/lilytub relative to their own directory.
PREFIX ?= $(HOME)/.local
BINDIR = $(abspath $(DESTDIR)$(PREFIX)/bin)
DATADIR = $(abspath $(DESTDIR)$(PREFIX)/share/lilytub)
DOCDIR = $(abspath $(DESTDIR)$(PREFIX)/share/doc/lilytub)
DOCS := README.md LICENSE NOTICE.md AUTHORS.md crates/lilytub/LICENSE-LLVM.txt
BINARIES := lilytub lilytub-scheme

.PHONY: help
help: ## Show this help
	@grep -E '^[a-zA-Z_-]+:.*?## ' $(MAKEFILE_LIST) | awk 'BEGIN {FS = ":.*?## "}; {printf "  %-18s %s\n", $$1, $$2}'

.PHONY: build
build: ## Build all crates (debug)
	cargo build --workspace

.PHONY: release
release: ## Build all crates (release)
	cargo build --workspace --release

RELEASE_BINARIES := $(addprefix target/release/,$(BINARIES))
SOURCES := Cargo.toml Cargo.lock $(shell find crates -type f)

# Only rebuild when sources changed, so `sudo make install` after
# `make release` doesn't run cargo as root. One cargo invocation builds
# all binaries, so the first one stands in for the rest.
RELEASE_STAMP := $(firstword $(RELEASE_BINARIES))
$(RELEASE_STAMP): $(SOURCES)
	cargo build --workspace --release
	touch $(RELEASE_BINARIES)

# On macOS, install also puts LilyTub Studio's app bundle into APPDIR:
# ~/Applications when PREFIX is under the home directory, /Applications
# otherwise (sudo sets HOME to root's).
ifeq ($(shell uname -s),Darwin)
STUDIO_APP_NAME := LilyTub Studio.app
STUDIO_APP := target/studio/release/bundle/macos/$(STUDIO_APP_NAME)
APPDIR ?= $(if $(filter $(HOME)/%,$(abspath $(PREFIX))),$(HOME)/Applications,/Applications)
INSTALL_APPDIR = $(abspath $(DESTDIR)$(APPDIR))
STUDIO_SOURCES := $(SOURCES) studio/build.mjs studio/package.json studio/package-lock.json \
	$(shell find studio/src playground/src -type f) \
	$(shell find studio/src-tauri -path studio/src-tauri/dist -prune -o -path studio/src-tauri/gen/schemas -prune -o -type f -print)
INSTALL_APP := install-app
endif

# A file target rather than the phony `studio`, so that `sudo make install`
# after a build doesn't build the app again as root.  Make can't name the
# bundle itself (a directory with a space in its name), so a stamp stands
# in for it.
STUDIO_APP_STAMP := target/studio/release/bundle/macos/.stamp
$(STUDIO_APP_STAMP): $(STUDIO_SOURCES)
	$(MAKE) studio-frontend
	cd studio && npx tauri build --bundles app
	touch $@

.PHONY: install-app
install-app: $(STUDIO_APP_STAMP) ## Install LilyTub Studio's app into APPDIR (macOS; part of install)
	install -d '$(INSTALL_APPDIR)'
	rm -rf '$(INSTALL_APPDIR)/$(STUDIO_APP_NAME)'
	ditto '$(STUDIO_APP)' '$(INSTALL_APPDIR)/$(STUDIO_APP_NAME)'

.PHONY: install
install: $(RELEASE_STAMP) $(INSTALL_APP) ## Install the binaries and data files under PREFIX (default ~/.local; DESTDIR supported), and on macOS LilyTub Studio into APPDIR
	install -d '$(BINDIR)'
	install -m 755 $(RELEASE_BINARIES) '$(BINDIR)'
	rm -rf '$(DATADIR)'
	cd crates/lilytub/data && find . -type d -exec install -d '$(DATADIR)/{}' \;
	cd crates/lilytub/data && find . -type f ! -name GNUmakefile -exec install -m 644 {} '$(DATADIR)/{}' \;
	install -d '$(DOCDIR)'
	install -m 644 $(DOCS) '$(DOCDIR)'

.PHONY: uninstall
uninstall: ## Remove what install put under PREFIX
	rm -f $(foreach b,$(BINARIES),'$(BINDIR)/$(b)')
	rm -rf '$(DATADIR)' '$(DOCDIR)'
ifdef STUDIO_APP_NAME
	rm -rf '$(INSTALL_APPDIR)/$(STUDIO_APP_NAME)'
endif

PLAYGROUND_WASM := target/wasm32-wasip1/wasm/lilytub.wasm

.PHONY: playground-wasm
playground-wasm: ## Build lilytub for WebAssembly (wasm32-wasip1)
	cargo build --profile wasm --target wasm32-wasip1 -p lilytub --no-default-features

PLAYGROUND_AUDIO_WASM := target/wasm32-unknown-unknown/wasm/lilytub_playground_audio.wasm

.PHONY: playground-audio-wasm
playground-audio-wasm: ## Build rumpl for the playground's playback (wasm32-unknown-unknown)
	cargo build --profile wasm --target wasm32-unknown-unknown -p lilytub-playground-audio

playground/node_modules: playground/package.json playground/package-lock.json
	cd playground && npm ci
	touch $@

.PHONY: playground
playground: playground-wasm playground-audio-wasm playground/node_modules ## Build the web playground into target/playground
	node playground/build.mjs $(PLAYGROUND_WASM) target/playground $(PLAYGROUND_AUDIO_WASM)

.PHONY: playground-test
playground-test: playground ## Typeset the playground's examples with the WebAssembly build
	node playground/smoke-test.mjs target/playground

.PHONY: playground-serve
playground-serve: playground ## Serve the web playground on http://localhost:8000/
	node playground/serve.mjs target/playground 8000

# LilyTub Studio, the desktop app (studio/), built with Tauri.  Its crate
# is a workspace of its own, so it is built by none of the targets above.
studio/node_modules: studio/package.json studio/package-lock.json
	cd studio && npm ci
	touch $@

.PHONY: studio-frontend
studio-frontend: playground-audio-wasm playground/node_modules studio/node_modules ## Build LilyTub Studio's page into studio/src-tauri/dist
	node studio/build.mjs $(PLAYGROUND_AUDIO_WASM)

.PHONY: studio-dev
studio-dev: studio-frontend ## Build and run LilyTub Studio (debug)
	cd studio/src-tauri && cargo run

.PHONY: studio
studio: studio-frontend ## Build LilyTub Studio's installers into target/studio/release/bundle
	cd studio && npx tauri build

.PHONY: studio-lint
studio-lint: studio-frontend ## Run clippy on LilyTub Studio and check its formatting
	cd studio/src-tauri && cargo clippy --all-targets -- -D warnings
	cd studio/src-tauri && cargo fmt -- --check

# The package includes the page (dist/), so it is built fresh first.  It
# depends on the lilytub and lilytub-scheme of the same version from
# crates.io, so publish those first.  The page and the schemas tauri-build
# writes are ignored by Git, which `cargo publish` takes for uncommitted
# changes, so it is allowed those after checking that the tracked files
# it is built from have none.
.PHONY: studio-publish
studio-publish: studio-frontend ## Publish LilyTub Studio to crates.io (after lilytub)
	git diff --quiet HEAD -- studio playground/src || { echo 'Commit the changes to studio/ and playground/src first'; exit 1; }
	cd studio/src-tauri && cargo publish --allow-dirty

.PHONY: test
test: ## Run all tests
	cargo test --workspace

.PHONY: lint
lint: ## Run clippy and check formatting
	cargo clippy --workspace --all-targets -- -D warnings
	cargo fmt --all -- --check

.PHONY: format
format: ## Apply clippy's fixes and format the code (also LilyTub Studio's)
	cargo clippy --workspace --all-targets --fix --allow-dirty > /dev/null 2>&1
	cargo fmt --all
	cd studio/src-tauri && cargo fmt

.PHONY: guile-expected
guile-expected: ## Regenerate expected Scheme test output with the reference Guile
	GUILE=$(GUILE) scripts/guile-tests.sh record

.PHONY: guile-modules
guile-modules: build ## Regenerate which built-ins Guile keeps out of (guile), with the reference Guile (needs upstream/guile)
	GUILE=$(GUILE) uv run --no-project python scripts/extract-guile-modules.py upstream/guile/module target/debug/lilytub-scheme crates/scheme/src/module_data.rs
	cargo fmt --all

.PHONY: guile-diff
guile-diff: build ## Compare LilyTub's Scheme with the expected Guile output
	scripts/guile-tests.sh diff

.PHONY: ly-expected
ly-expected: ## Regenerate expected engine test output with the reference LilyPond
	scripts/ly-tests.sh record

.PHONY: ly-diff
ly-diff: build ## Compare LilyTub's ly: procedures with the expected LilyPond output
	scripts/ly-tests.sh diff

.PHONY: file-expected
file-expected: ## Regenerate expected parser and trace test output with the reference LilyPond
	scripts/parse-tests.sh record

.PHONY: file-diff
file-diff: build ## Compare LilyTub's parser output and event traces with the expected LilyPond output
	scripts/parse-tests.sh diff

.PHONY: regression-ref
regression-ref: ## Render LilyPond's regression tests with the reference LilyPond (needs upstream/lilypond)
	scripts/regression.sh ref

.PHONY: regression-diff
regression-diff: build ## Render LilyPond's regression tests with LilyTub and compare the SVGs
	scripts/regression.sh ours
	scripts/regression.sh compare numeric numeric-big different ours-failed

.PHONY: generate
generate: ## Regenerate the tables extracted from the upstream sources (needs upstream/lilypond and upstream/fontconfig)
	uv run --no-project python scripts/extract-grammar.py upstream/lilypond/lily/parser.yy crates/lilytub/grammar
	uv run --no-project python scripts/extract-defines.py upstream/lilypond crates/lilytub/src/ly/defines.rs
	uv run --no-project python scripts/extract-interfaces.py upstream/lilypond crates/lilytub/src/grob_interface_data.rs
	uv run --no-project python scripts/extract-translators.py upstream/lilypond crates/lilytub/src/translator_data.rs
	uv run --no-project python scripts/extract-orth.py upstream/fontconfig crates/lilytub/src/font/fc_lang_data.rs
	uv run --no-project python scripts/extract-generic.py upstream/fontconfig crates/lilytub/src/font/fc_generic_data.rs
	uv run --no-project python scripts/extract-aliases.py upstream/fontconfig crates/lilytub/src/font/fc_aliases.rs
	uv run --no-project python scripts/extract-authors.py upstream/lilypond AUTHORS.md
	cargo fmt --all
