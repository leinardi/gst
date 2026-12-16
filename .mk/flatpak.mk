#
# Copyright 2026 Roberto Leinardi.
#
# This program is free software: you can redistribute it and/or modify
# it under the terms of the GNU General Public License as published by
# the Free Software Foundation, either version 3 of the License, or
# (at your option) any later version.
#
# This program is distributed in the hope that it will be useful,
# but WITHOUT ANY WARRANTY; without even the implied warranty of
# MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
# GNU General Public License for more details.
#
# You should have received a copy of the GNU General Public License
# along with this program.  If not, see <https://www.gnu.org/licenses/>.
#

ifndef MK_LOCAL_FLATPAK_INCLUDED
MK_LOCAL_FLATPAK_INCLUDED := 1

# Local snippet (NOT part of make-common): the Flatpak builds. Every builder and linter call goes
# through the org.flatpak.Builder Flatpak (flatpak-builder and flatpak-builder-lint at Flathub's
# versions), which needs --disable-rofiles-fuse. Both manifests build the engine modules first
# (build-aux/modules/). The Devel manifest builds com.leinardi.Cautes.Devel from the checkout with the
# network allowed during the build (cargo fetches the crates) and runs meson test, the engine
# self-test included; the stable manifest is the offline, Flathub-style build, whose crates come
# from the generated build-aux/cargo-sources.json. With --ccache the Devel build keeps cargo's home
# and target directory in .flatpak-builder/ccache, so a rebuild compiles the workspace crates only
# (src/meson.build).

FLATPAK ?= flatpak
FLATPAK_BUILDER ?= $(FLATPAK) run org.flatpak.Builder
FLATPAK_BUILDER_LINT ?= $(FLATPAK) run --command=flatpak-builder-lint org.flatpak.Builder
UV ?= uv
# The installation flatpak-builder installs the build dependencies into and reads them from. CI
# passes --system: its container ships the GNOME SDK in the system installation, which a --user
# build does not see.
FLATPAK_INSTALLATION ?= --user

FLATPAK_DEVEL_ID := com.leinardi.Cautes.Devel
FLATPAK_STABLE_ID := com.leinardi.Cautes
FLATPAK_DEVEL_MANIFEST := build-aux/$(FLATPAK_DEVEL_ID).json
FLATPAK_STABLE_MANIFEST := build-aux/$(FLATPAK_STABLE_ID).json
FLATPAK_MANIFESTS := $(FLATPAK_STABLE_MANIFEST) $(FLATPAK_DEVEL_MANIFEST)
FLATPAK_ARCH ?= $(shell uname -m)
FLATPAK_DIR ?= _flatpak
FLATPAK_REPO := $(FLATPAK_DIR)/repo
FLATPAK_BUNDLE := $(FLATPAK_DIR)/$(FLATPAK_DEVEL_ID).flatpak
FLATPAK_BUILDER_ARGS := $(FLATPAK_INSTALLATION) --force-clean --disable-rofiles-fuse --ccache \
    --install-deps-from=flathub --repo=$(FLATPAK_REPO)

# flatpak-cargo-generator.py from flatpak-builder-tools, pinned by commit and checked by digest
# before it runs. It declares its Python dependencies inline, so uv runs it without a virtualenv.
CARGO_SOURCES := build-aux/cargo-sources.json
CARGO_GENERATOR_COMMIT := 41c20aa10819cdb2a4f3ca171758a96d1955c018
CARGO_GENERATOR_SHA256 := 0a2db6be87d75910facef28ab46d4d6460802e8419ab850d0caa6a364d26b380
CARGO_GENERATOR_URL := https://raw.githubusercontent.com/flatpak/flatpak-builder-tools/$(CARGO_GENERATOR_COMMIT)/cargo/flatpak-cargo-generator.py
CARGO_GENERATOR := $(FLATPAK_DIR)/tools/flatpak-cargo-generator-$(CARGO_GENERATOR_COMMIT).py

.PHONY: flatpak-build
flatpak-build: ## Build the Devel Flatpak into _flatpak/repo (runs meson test inside the SDK)
	$(FLATPAK_BUILDER) $(FLATPAK_BUILDER_ARGS) $(FLATPAK_DIR)/build $(FLATPAK_DEVEL_MANIFEST)

# An install for trying the application skips meson test: its cargo test is make verify's again,
# and the engine self-test guards the engine modules, whose changes go through flatpak-build.
# FLATPAK_TESTS=1 runs them here too.
FLATPAK_TESTS ?= 0
FLATPAK_INSTALL_TEST_ARGS := $(if $(filter 1,$(FLATPAK_TESTS)),,--disable-tests)

.PHONY: flatpak-install
flatpak-install: ## Build the Devel Flatpak and install it for the user, without meson test (FLATPAK_TESTS=1 runs it)
	$(FLATPAK_BUILDER) $(FLATPAK_BUILDER_ARGS) $(FLATPAK_INSTALL_TEST_ARGS) --install $(FLATPAK_DIR)/build $(FLATPAK_DEVEL_MANIFEST)

.PHONY: flatpak-bundle
flatpak-bundle: flatpak-build ## Export the Devel build as a single-file bundle, _flatpak/com.leinardi.Cautes.Devel.flatpak
	$(FLATPAK) build-bundle $(FLATPAK_REPO) $(FLATPAK_BUNDLE) $(FLATPAK_DEVEL_ID)

# The stable manifest lists cargo-sources.json, so the linter needs it to read that manifest.
.PHONY: flatpak-lint-manifest
flatpak-lint-manifest: $(CARGO_SOURCES) ## Lint the stable and Devel manifests with flatpak-builder-lint
	@set -e; for manifest in $(FLATPAK_MANIFESTS); do \
		echo "flatpak-builder-lint manifest $$manifest"; \
		$(FLATPAK_BUILDER_LINT) manifest "$$manifest"; \
	done

# The repository check wants the metainfo screenshots mirrored, which a local Devel build does not
# do, so locally it may still report them.
.PHONY: flatpak-lint-repo
flatpak-lint-repo: ## Lint the repository flatpak-build exported (a release gate; locally the screenshots may be reported unmirrored)
	@test -d $(FLATPAK_REPO) || { echo "$(FLATPAK_REPO) does not exist; run make flatpak-build first" >&2; exit 1; }
	$(FLATPAK_BUILDER_LINT) repo $(FLATPAK_REPO)

# The launch smoke test of the bundle just built (scripts/smoke-test.sh): a fresh user installation,
# a headless weston, the window mapped, app.quit, exit status 0.
.PHONY: smoke-test
smoke-test: flatpak-bundle ## Launch the Devel bundle on a headless weston, wait for the window, quit it (exit 0)
	scripts/smoke-test.sh $(FLATPAK_BUNDLE)

# The demo's capture with the installed Devel Flatpak (scripts/demo-capture.sh): every shot of the
# manifest on a private headless weston, into _demo/captures/.
DEMO_CAPTURE_DIR ?= _demo/captures

.PHONY: demo-capture
demo-capture: flatpak-install ## Capture the demo's shots with the installed Devel Flatpak into _demo/captures (needs weston)
	scripts/demo-capture.sh $(DEMO_CAPTURE_DIR)

# Every test kind through the harness of the bundle just built (scripts/harness-check.sh): a fresh
# user installation, each kind for HARNESS_SECONDS, its record replayed to the same verdict.
HARNESS_SECONDS ?= 20

.PHONY: harness-check
harness-check: flatpak-bundle ## Run every test kind through the Devel bundle's harness and replay each record
	scripts/harness-check.sh $(FLATPAK_BUNDLE) $(HARNESS_SECONDS)

# Every radix set of every FFT length Cautes runs, on the bundle's Mlucas build (scripts/radix-sweep.sh):
# a sweep and a two-pass loop per length; RADIX_SWEEP_OPTIONS=--coverage adds All Cores at sizes
# Medium and Large for two rotations each. The logs and the summary go to RADIX_SWEEP_DIR.
RADIX_SWEEP_BUILD ?= $(if $(filter aarch64,$(shell uname -m)),asimd,avx2)
RADIX_SWEEP_DIR ?= _radix-sweep
RADIX_SWEEP_OPTIONS ?=

.PHONY: radix-sweep
radix-sweep: flatpak-bundle ## Run every Mlucas radix set of every FFT length Cautes uses on the Devel bundle
	scripts/radix-sweep.sh $(FLATPAK_BUNDLE) $(RADIX_SWEEP_BUILD) $(RADIX_SWEEP_DIR) $(RADIX_SWEEP_OPTIONS)

# The fault-injection campaign of spike 5 through the supervisor (scripts/campaign/): first the
# comparison proved on the fake engine built from this tree, then the trials on the bundle just
# built, each judged by the supervisor and by the reference classifier, which must agree.
.PHONY: campaign-prove
campaign-prove: ## Prove the campaign's comparison on the fake engine through cautes harness trial
	scripts/campaign/prove.sh

.PHONY: campaign
campaign: flatpak-bundle campaign-prove ## Run the fault-injection campaign through the Devel bundle's trial mode
	scripts/campaign/campaign.sh $(FLATPAK_BUNDLE)

# The stable build gate: the Flathub-style manifest from a clean state directory, so nothing comes
# from a cache. Its build phase has no network (only flatpak-builder's download phase fetches
# sources), so it proves cargo-sources.json is enough for an offline build; then the binary, the
# engines and their licences are checked in its /app.
FLATPAK_STABLE_STATE := $(FLATPAK_DIR)/stable-state
FLATPAK_STABLE_BUILD := $(FLATPAK_DIR)/stable-build

.PHONY: flatpak-build-stable
flatpak-build-stable: $(CARGO_SOURCES) ## Build the stable manifest offline from a clean state, then check its binaries and licences
	rm -rf $(FLATPAK_STABLE_STATE)
	$(FLATPAK_BUILDER) $(FLATPAK_INSTALLATION) --force-clean --disable-rofiles-fuse --install-deps-from=flathub \
	    --state-dir=$(FLATPAK_STABLE_STATE) $(FLATPAK_STABLE_BUILD) $(FLATPAK_STABLE_MANIFEST)
	scripts/check-flatpak-app.sh $(FLATPAK_STABLE_BUILD) $(FLATPAK_STABLE_ID) $(FLATPAK_ARCH)

$(CARGO_GENERATOR):
	mkdir -p $(@D)
	curl -fsSL -o $@.download $(CARGO_GENERATOR_URL)
	echo "$(CARGO_GENERATOR_SHA256)  $@.download" | sha256sum --check --quiet
	mv $@.download $@

$(CARGO_SOURCES): Cargo.lock $(CARGO_GENERATOR)
	$(UV) run --script $(CARGO_GENERATOR) Cargo.lock -o $@

.PHONY: cargo-sources
cargo-sources: $(CARGO_SOURCES) ## Regenerate build-aux/cargo-sources.json from Cargo.lock (network required)

endif  # MK_LOCAL_FLATPAK_INCLUDED
