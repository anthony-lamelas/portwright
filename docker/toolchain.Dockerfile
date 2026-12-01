# Everything needed to build, lint, and test a port. It stays in this image so
# running the harness doesn't require installing Rust on the host.
# Other Pythons a run can also compare on; see the end of this file.
FROM python:3.11.18-bookworm AS python311
FROM python:3.13.18-bookworm AS python313

FROM python:3.12.14-bookworm

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH

# Optional: trust extra CAs, for networks that re-sign TLS (a cloud container's
# egress proxy, say). Pass a PEM file of one or more certificates with
# --secret id=extra_ca,src=<file>; without it this step does nothing. They go into the
# system store, which curl, rustup and cargo read, and Claude Code reads the same store.
RUN --mount=type=secret,id=extra_ca \
    if [ -s /run/secrets/extra_ca ]; then \
      awk '/BEGIN CERTIFICATE/{n++} n{print > ("/usr/local/share/ca-certificates/portwright-extra-" n ".crt")}' \
        /run/secrets/extra_ca \
      && update-ca-certificates; \
    fi
ENV NODE_EXTRA_CA_CERTS=/etc/ssl/certs/ca-certificates.crt

RUN apt-get update && apt-get install -y --no-install-recommends clang lld && rm -rf /var/lib/apt/lists/*
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal \
      --default-toolchain stable -c clippy -c rustfmt -c llvm-tools-preview \
    && rustup toolchain install nightly --profile minimal
RUN pip install --no-cache-dir "maturin>=1.7,<2"
RUN cargo install --locked cargo-nextest cargo-llvm-cov cargo-mutants cargo-deny cargo-fuzz \
    && rm -rf /opt/cargo/registry /opt/cargo/git
RUN chmod -R a+rwX /opt/cargo /opt/rustup
# freezegun: a test dependency of ported libraries (humanize); tzdata and attrs: a
# dependency and a test dependency of python-dateutil 4; PyYAML: a test dependency of
# Python-Markdown (its command line reads YAML config).
RUN pip install --no-cache-dir "pytest>=8" "hypothesis>=6.100" "coverage>=7.5" "freezegun>=1.5" "tzdata>=2025.2" "attrs>=21.2" "PyYAML>=6.0"
# Claude Code for agent sandboxes, pinned so runs are repeatable.
# pipefail: a failed download must fail the build, not leave a dangling link.
RUN HOME=/opt/claude bash -o pipefail -c 'mkdir -p $HOME && curl -fsSL https://claude.ai/install.sh | bash -s 2.1.316' \
    && ln -s /opt/claude/.local/bin/claude /usr/local/bin/claude \
    && chmod -R a+rX /opt/claude \
    && claude --version

# Extra Pythons, so a run can also compare on other versions (run --also-python),
# copied from the official images (their binaries find their libraries relative to
# themselves). Each gets the tools the checks need, and is on the PATH as python3.X.
COPY --from=python311 /usr/local/ /opt/python3.11/
COPY --from=python313 /usr/local/ /opt/python3.13/
RUN for v in 3.11 3.13; do \
      ln -sf "/opt/python$v/bin/python$v" "/usr/local/bin/python$v" \
      && "python$v" -m pip install --no-cache-dir -q --disable-pip-version-check \
           "pytest>=8" "hypothesis>=6.100" "coverage>=7.5" "freezegun>=1.5" "tzdata>=2025.2" "attrs>=21.2" "PyYAML>=6.0" \
      && "python$v" -c "import hypothesis, pytest"; \
    done

# PyO3 for strict bindings: Display and Debug of Python objects write only the type's
# name, never running CPython's str() or repr() (open item AB). Strict ports patch
# pyo3 to this path; its version must match their Cargo.lock.
COPY strict_pyo3.py /opt/strict_pyo3.py
RUN curl -sSfL https://static.crates.io/crates/pyo3/0.29.3/download | tar xz -C /opt \
    && mv /opt/pyo3-0.29.3 /opt/pyo3-strict \
    && python3 /opt/strict_pyo3.py /opt/pyo3-strict \
    && chmod -R a+rX /opt/pyo3-strict

WORKDIR /work
