# Releasing

For maintainers. A release has two parts: a version tag builds the command line tool and creates the GitHub release, and
three workflows, started by hand, publish the packages to crates.io, npm and PyPI. No registry token is stored on
GitHub.

## Once: the repository

1. Push `main` to a private repository and wait until `ci.yml` and `audit.yml` are green on all runners. The workflow
   `pages.yml` runs on this push too and fails, because Pages is not set up yet.
2. Make the repository public. Attestations of a private repository need GitHub Enterprise Cloud.
3. **Settings → Advanced Security → Private vulnerability reporting**: enable it right after that. It exists only for
   public repositories, and `SECURITY.md`, the code of conduct and the issue form link to it.
4. **Settings → Pages → Source**: GitHub Actions. Then start the workflow **Pages** by hand. It publishes the folder
   `site/` as it is, and from now on does so with every push to `main` that changes it.
5. **Settings → Environments**: create `crates-io`, `npm` and `pypi`. For each, allow deployments only from tags `v*`,
   and add yourself as a required reviewer. Without this step GitHub creates them without any protection.
6. **Settings → Rules**: protect `main`, require the jobs of `ci.yml` and `audit.yml`, and restrict who can create tags
   `v*`.

## Once: the registries

Three crates go to crates.io, in this order: `memoryd`, `memoryd-models`, which has it as an optional dependency, and
`memoryd-cli`, which needs the first and has the second as an optional dependency. On npm and PyPI there are two
packages, `memoryd` and `memoryd-models`, which do not depend on each other. All of them have the same version.

Nothing has been published as of 25 December 2026. Check that the names are still free: `memoryd`, `memoryd-models` and
`memoryd-cli` on crates.io, `memoryd`, `memoryd-models` and the eight `-<platform>` of each on npm, `memoryd` and
`memoryd-models` on PyPI.

All three registries support trusted publishing: they accept the identity of a workflow instead of a token. PyPI does so
from the first release. crates.io and npm need a package that exists, so their first version is published from your own
computer.

### PyPI

On [pypi.org](https://pypi.org/manage/account/publishing/) add two pending publishers for GitHub before the first
release, which differ in the name of the project only:

| Field | Value |
|---|---|
| PyPI project name | `memoryd`, and `memoryd-models` |
| Owner | `nicolaswehmeyer` |
| Repository name | `memoryd` |
| Workflow name | `publish-pypi.yml` |
| Environment name | `pypi` |

They do not reserve the names. The first run of the workflow for a package creates its project.

### crates.io

1. Create a token on [crates.io](https://crates.io/settings/tokens) with the scope `publish-new` and a short expiry.
2. Publish the first version from a clean checkout of the tag, then revoke the token:

   ```sh
   cargo login
   cargo publish --locked -p memoryd -p memoryd-models -p memoryd-cli
   cargo logout
   ```

   cargo uploads them in the order of their dependencies and waits until each is available. If it stops halfway, name
   only the crates that are missing.
3. For each of the three crates, under **Settings → Trusted Publishing**, add GitHub with the owner `nicolaswehmeyer`,
   the repository `memoryd`, the workflow `publish-crates.yml` and the environment `crates-io`.

### npm

`memoryd` and `memoryd-models` each have one optional dependency per platform with the compiled addon, so there are
eighteen packages. The account needs two-factor authentication.

1. Start the workflow **Publish to npm** on the tag for each of the two packages, without the option to upload. Download
   the artifacts `npm-packages-memoryd` and `npm-packages-memoryd-models` and unpack each into an empty folder of its
   own.
2. Publish the first version, in each folder. The package itself comes last, because it needs the others:

   ```sh
   npm login
   package=memoryd  # and memoryd-models in the other folder
   for file in "$package"-{darwin,linux,win32}-*.tgz "$package"-[0-9]*.tgz; do
     npm publish "./$file" --access public
   done
   ```

   This version has no provenance, because it does not come from a workflow.
3. **Shortly before the second release**, allow the workflow to publish. The permission expires if it is not used within
   two days. It needs npm 11.15 or later:

   ```sh
   for package in memoryd memoryd-models; do
     for name in "$package" "$package"-darwin-{arm64,x64} "$package"-linux-{arm64,x64}-{gnu,musl} "$package"-win32-{arm64,x64}-msvc; do
       npm trust github "$name" --repository nicolaswehmeyer/memoryd --file publish-npm.yml --environment npm --allow-publish
     done
   done
   ```

4. When that release is published, set **Settings → Publishing access** of all eighteen packages to "Require two-factor
   authentication and disallow tokens".

The npm workflow publishes under the tag `latest`, and a prerelease under `next`.

## Every release

1. Set the version in the root `Cargo.toml`, in the dependencies on `memoryd` and `memoryd-models` in
   `crates/memoryd-cli`, `crates/memoryd-models` and `bench`, and in `Cargo.toml` and `package.json` of the four
   bindings. Give the entry in `CHANGELOG.md` its version and date. Then update the lock files:

   ```sh
   cargo update --workspace
   for binding in node node-models python python-models; do
     cargo update --workspace --manifest-path "bindings/$binding/Cargo.toml"
   done
   (cd bindings/node && npm install --package-lock-only)
   (cd bindings/node-models && npm install --package-lock-only)
   scripts/check-version.sh v1.2.3
   ```

   `npm run build` writes the version into the `binding.js` of both npm packages as well. Commit that too. If an update
   changed the dependencies, `scripts/notices.sh` writes the six files `THIRD-PARTY-NOTICES` again: for the program, for
   the program with the feature `models`, which is in `crates/memoryd-cli/models`, for the two npm packages, and for the
   two packages of Python with their source distributions. The crates are source and need none.
2. Merge the change into `main` and wait until CI and the audit are green. The release workflow does not run the tests.
3. Start the three publishing workflows on `main` without the option to upload, those for npm and PyPI for each of the
   two packages. They build and test every package.
4. Tag the commit and push the tag:

   ```sh
   git tag v1.2.3
   git push origin v1.2.3
   ```

   `release.yml` compares the tag with the manifests, builds the program for seven targets and creates the release with
   the archives, `SHA256SUMS` and generated notes. The programs are built without the feature `models`. Every archive
   has the two licences and `THIRD-PARTY-NOTICES`. A version with a hyphen, such as `v1.2.3-rc.1`, becomes a prerelease.
5. Read the notes and correct them.
6. Start **Publish to crates.io**, and **Publish to npm** and **Publish to PyPI** for each of the two packages, with the
   option to upload. Choose the tag under "Use workflow from"; on a branch the upload is refused.

A version that is published cannot be replaced on any of the registries. If it is broken, use `cargo yank`,
`npm deprecate` or "Yank" on PyPI, and release the next version. If the npm workflow stops halfway, start it again: it
leaves out what is already published. cargo refuses a version that is there already, so after a stop between two crates
publish the missing ones by hand, as for the first version.

## Why the archives have no models

The archives contain the default build, which searches by words only and has no network code. Search by meaning needs a
build from source with `--features models`. A second set of archives with that feature was considered for version 0.1
and left out:

- **Targets.** CI builds the program with the feature on x86_64 Linux and Windows and on arm64 macOS. It has not been
  built with the C runtime linked statically on Windows, which `release.yml` does, or for musl.
- **Notices** are no obstacle any more: `crates/memoryd-cli/models/THIRD-PARTY-NOTICES` covers this build. Who passes on
  a program built with the feature adds it.

Size is no obstacle: with the settings of `release.yml` the program for macOS on arm64 has 15.0 MB with the feature and
8.0 MB without, and its archive 6.9 MB and 3.7 MB.

## What has not been run

The two publishing workflows took on the packages `memoryd-models` for version 0.2, and have not run for them yet. All
four addons for Linux were built with the version of zig that they use, and those for arm64 passed their tests in Alpine
and Debian. The addons for macOS on Intel and for Windows, on arm64 above all, are built for the first time by these
workflows, so start them without the option to upload well before a release. TLS comes from `aws-lc-sys`, which compiles
C and assembler and is the part most likely to need something that a runner does not have.

## Check a download

```sh
sha256sum --check --ignore-missing SHA256SUMS
gh attestation verify memoryd-v1.2.3-x86_64-unknown-linux-gnu.tar.gz --repo nicolaswehmeyer/memoryd
```

The attestation proves that the file was built by a workflow of this repository. The checksum only shows that the
download is complete.

The programs are not signed for macOS and Windows. A browser marks a download, and the system then warns before the
first start.

## Why the release workflow is written by hand

[dist](https://github.com/axodotdev/cargo-dist) was tried with version 0.34. It plans the same seven archives and also
writes installers for the shell and PowerShell. Its workflow has 300 generated lines, installs dist and Rust by piping a
download into a shell, uses actions by tag and not by commit, and gives most jobs write access to the repository. The
matrix in `release.yml` does what is needed here and can be read in one go. If installers are wanted, dist is the way to
get them; they should not be written by hand.
