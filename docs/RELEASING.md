# LXMF-rs Release Strategy

This document describes the release pipeline implemented in
`.github/workflows/release.yml`. The older `release-bundles.yml` workflow is
retained as a manual-only legacy workflow and does not trigger on release tags.

## What every release ships

| Deliverable | Artifacts | Produced by |
|---|---|---|
| Linux static binaries (musl) | `fabric_<ver>_linux-x86_64.tar.gz`, `…_linux-aarch64.tar.gz`, `…_linux-armv7.tar.gz` | `build` job |
| Raspberry Pi | aarch64 (Pi 4/5, 64-bit OS) and armv7/armhf (32-bit OS) static builds above | `build` job |
| Debian / RPM packages | `fabric_<ver>_{amd64,arm64,armhf}.{deb,rpm}` (nfpm) | `package-linux` job |
| Windows | `fabric_<ver>_windows-x86_64.zip` + `fabric_<ver>_x64.msi` (native signing when credentials are configured) | `package-windows` job |
| macOS | `fabric_<ver>_macos-universal.tar.gz` (lipo universal2, optional codesign; notarization is not wired), the two per-architecture archives, `SHA256SUMS-macos.txt` + cosign bundle | `release-macos.yml` (separate workflow) |
| OCI container | `ghcr.io/freetakteam/lxmf-rs:<ver>` (and `:latest` for stable releases only), multi-arch (amd64 + arm64) | `container` job |
| SBOM | CycloneDX per app crate (`sbom-reticulumd.cdx.json`, `sbom-lxmf-cli.cdx.json`, `sbom-rns-tools.cdx.json`) + `sbom-container.cdx.json` | `sbom` and `container` jobs |
| Checksums | `SHA256SUMS.txt` + `SHA256SUMS.txt.cosign.bundle` (keyless sigstore signature) | `release` job |
| Provenance | GitHub build-provenance attestations for every release file and for the container image | `release` and `container` jobs |
| Homebrew | Stable-release formula update when tap credentials are configured | `homebrew` job of `release-macos.yml` |

All Linux targets are built against musl with `+crt-static`, so the shipped
binaries are fully static (SQLite is bundled via rusqlite's `bundled` feature,
and the Linux dbus dependency enables vendoring). The Linux packages reuse the
release binaries. The container is built from the same release commit for its
declared architectures; verify its provenance and digest separately.

## Pipeline overview

```
prepare ─► build (matrix: linux-musl x3, windows)
    │         ├─► package-linux (nfpm → .deb/.rpm x3 arches)
    │         ├─► package-windows (sign → ZIP + WiX MSI → sign)
    │         ├─► sbom (cargo-sbom per app crate)
    │         └─► container (buildx amd64+arm64 → ghcr, cosign sign, attest, syft SBOM)
    └─► release (SHA256SUMS → cosign sign-blob → attest-build-provenance → gh release)
              ├─► publish-crates (queues crates-io-publish.yml)
              └─► publish-macos (queues release-macos.yml)

release-macos.yml:
prepare ─► build (macos x2) ─► package (lipo, optional codesign)
              └─► publish (SHA256SUMS-macos.txt → cosign → attest → gh release upload)
                        └─► homebrew (render formula with sha256 → push to homebrew-tap)
```

### macOS is published separately

The Release workflow does not build macOS. After it publishes, it queues
`release-macos.yml`, which builds both macOS architectures from the tag,
attaches the three archives to the existing release and updates Homebrew. A
hosted macOS runner that never arrives (GitHub cancels such a job after about
20 minutes) therefore leaves the release published without macOS instead of
blocking it. Until that workflow succeeds, the release has no macOS assets and
Homebrew still serves the previous version.

To publish macOS for a release that lacks it, or to retry:

```bash
gh workflow run release-macos.yml --ref main -f version=v<version>
```

The macOS archives are listed in `SHA256SUMS-macos.txt`, not in
`SHA256SUMS.txt`, because the main checksum file is signed before macOS is
built. The workflow never replaces an asset that is already on the release.

## Cutting a release

1. Bump `VERSION` and the crate versions (`cargo xtask` release helpers already
   exist for crates.io publishing). Align public dependency requirements and
   include the separately published `reticulum-rs-zeromq` transport. Keep
   `license-file.workspace = true` on publishable first-party packages; the
   existing license and conditional secondary notice travel together.
2. Run `cargo xtask release-check` and the applicable exact-commit hosted
   gates. This includes the existing license/security checks and Cargo package
   notice validation. Choose a new version and tag the reviewed commit:

   ```bash
   release_version="$(cat VERSION)"
   git tag -a "v${release_version}" -m "LXMF-rs v${release_version}"
   git push origin "v${release_version}"
   ```

   Published tags are immutable. v0.14.0 is already published; do not recreate
   it for the next release.
3. The workflow runs end to end. A manual dry run is available via
   **Actions → Release → Run workflow** (set `publish: false` to build and
   smoke-test everything without publishing).
4. Record the exact tag/commit and terminal outcomes for platform/OCI and
   crates.io publication, independent interoperability, and performance.
   Verify public downloads, checksums and provenance before describing the
   release as verified. Run **Fabric release qualification** on the published
   tag and link its report from the release notes before claiming compatibility
   with stamp-enforcing RNS 1.6.2 / LXMF 1.3.2 peers
   ([runbook](runbooks/release-qualification.md)). Update the release notes
   without promoting unrelated hardware or production claims.
5. Update `[published]` in `docs/releases/release-record.toml` (version, date,
   release notes, minimum Rust, crates.io state; add or remove `[prerelease]`)
   and regenerate the version-dependent sections of the README, Getting
   started, SDK quickstart, documentation map and roadmap:

   ```bash
   python3 tools/scripts/release_docs.py
   python3 tools/scripts/release_docs.py --check
   python3 tools/scripts/release_docs.py --verify-published
   ```

   `--check` runs in the CI doc stage and `cargo xtask release-check`. The
   **Release documentation** workflow runs after crates.io publication and
   daily: it fails while the record names an older release than GitHub's
   latest or misstates crates.io publication, then installs the documented
   Linux archive on a clean runner, runs the README first-delivery block and
   builds the documented crates in a fresh project. Record a partial crates.io
   publication as `crates_io = "partial"` with the missing packages; the
   generated snippets then use the release tag for those packages.

Pre-release tags containing `-rc`, `-alpha`, `-beta`, or `preview` are
published as GitHub pre-releases automatically.

## Secrets to configure

| Secret | Purpose | Required? |
|---|---|---|
| `GITHUB_TOKEN` | Release upload, ghcr push, attestations | Automatic |
| `AZURE_TENANT_ID`, `AZURE_CLIENT_ID`, `AZURE_CLIENT_SECRET`, `AZURE_TS_ENDPOINT`, `AZURE_TS_ACCOUNT_NAME`, `AZURE_TS_CERT_PROFILE` | Windows/MSI signing via Azure Trusted Signing | Optional — builds are unsigned if absent |
| `APPLE_CERTIFICATE_BASE64` (p12), `APPLE_CERTIFICATE_PASSWORD`, `APPLE_ID`, `APPLE_APP_PASSWORD`, `APPLE_TEAM_ID` | macOS codesign (notarization is not currently wired) | Optional — builds are unsigned if absent |
| `HOMEBREW_TAP_TOKEN` | PAT with write access to `FreeTAKTeam/homebrew-tap` | Optional — tap update skipped if absent |

Every optional integration degrades gracefully: the workflow notices in the log
and continues, so a fork or a fresh setup still produces a complete unsigned
release.

## Verifying a release

```sh
# Example: verify the existing v0.14.0 release, using its downloaded files.
release_version=0.14.0

# 1. Download the artifact set plus checksums and signature bundle, then:
sha256sum -c SHA256SUMS.txt

# 2. Verify the checksum signature (keyless, against the CI identity):
cosign verify-blob \
  --bundle SHA256SUMS.txt.cosign.bundle \
  --certificate-identity-regexp "https://github.com/FreeTAKTeam/LXMF-rs/.github/workflows/release.yml.*" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com \
  SHA256SUMS.txt

# 3. Verify build provenance of any file:
gh attestation verify "lxmf-rs_${release_version}_linux-x86_64.tar.gz" --owner FreeTAKTeam

# 4. Verify the container image:
cosign verify "ghcr.io/freetakteam/lxmf-rs:${release_version}" \
  --certificate-identity-regexp "https://github.com/FreeTAKTeam/LXMF-rs/.*" \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
gh attestation verify "oci://ghcr.io/freetakteam/lxmf-rs:${release_version}" --owner FreeTAKTeam
```

## Consumer usage

```sh
# Container (works on Raspberry Pi OS 64-bit too):
# The image's anonymous volume is writable by UID 65532. For a bind mount,
# prepare the host directory for the image's nonroot user first:
mkdir -p data && sudo chown 65532:65532 data
docker run --rm -v $PWD/data:/data ghcr.io/freetakteam/lxmf-rs:latest

# Homebrew:
brew tap freetakteam/tap && brew install lxmf-rs

# Debian/Ubuntu/Raspberry Pi OS:
sudo dpkg -i lxmf-rs_0.14.0_arm64.deb     # or amd64 / armhf

# Fedora/RHEL/openSUSE:
sudo rpm -i lxmf-rs_0.14.0_arm64.rpm     # or amd64 / armhf
```

The optional Homebrew step was skipped for v0.14.0; check the tap's available
version before using it. Downloaded archive/package names above match that
release's assets.

## Design notes

- **Why musl static builds?** One binary per architecture runs on every Linux
  distro regardless of glibc version, and the same binaries can go straight
  into a `distroless/static` image with no libc at all.
- **Why nfpm instead of cargo-deb/cargo-generate-rpm?** nfpm builds both .deb
  and .rpm from a single config and does not require editing crate manifests.
- **Why Azure Trusted Signing?** It is the current Microsoft-recommended path
  for OSS code signing and needs no hardware token or certificate files in CI.
  A classic PFX + `signtool` flow can replace that step if the project prefers.
- **Why GitHub artifact attestations?** `actions/attest-build-provenance`
  provides SLSA-style provenance backed by sigstore with no key management;
  `gh attestation verify` is the consumer-side check. The cosign-signed
  checksums cover consumers outside the GitHub ecosystem.
- **Raspberry Pi coverage** is the stock aarch64 and armv7 musl targets; they
  run on Pi 3/4/5 and Zero 2 W under both 64-bit and 32-bit Raspberry Pi OS.
