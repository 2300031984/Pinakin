# Releasing Pinakin

A release starts with a tag. Pushing a tag such as `v0.1.0` runs
[`.github/workflows/release.yml`](../.github/workflows/release.yml), which:

1. checks that the tag and every file that names the version agree
   (`packaging/check-version.sh`);
2. runs CI (formatting, clippy, every test) and the package workflow: the
   source tarball, then a package for each distro, each built and
   install-tested in a clean container of that distro;
3. only if all of that passes, collects the release files, writes
   `SHA256SUMS` and the release notes, makes a signed build attestation for
   each file, and uploads them to a **draft** release.

Nothing is published by the workflow. You review the draft and publish it
yourself. The decisions behind this are D100 to D110 in
[decisions.md](decisions.md).

The files in each release:

| File | For |
| --- | --- |
| `pinakin-VERSION-1.fc44.x86_64.rpm`, `…fc45…` | Fedora 44 and 45 |
| `pinakin-VERSION-1.suse.tw.x86_64.rpm` | openSUSE Tumbleweed |
| `pinakin-VERSION-1.suse.lp160.x86_64.rpm` | openSUSE Leap 16.0 |
| `pinakin-VERSION-1-x86_64.archlinux.pkg.tar.zst` | Arch Linux |
| `pinakin_VERSION-1+deb13_amd64.deb` | Debian 13 |
| `pinakin_VERSION-1+ubuntu24.04_amd64.deb`, `…ubuntu26.04…` | Ubuntu 24.04 and 26.04 |
| `pinakin-VERSION.tar.gz` | the source; every package is built from it |
| `PKGBUILD` | Arch's build file, with the tarball's sha256; the AUR gets this one |
| `SHA256SUMS` | the sha256 of every other file |

## 1. Bump the version

On a branch, change the version in each of these files.
`packaging/check-version.sh` checks all of them, and the release workflow
refuses a tag that doesn't match:

| File | What to change |
| --- | --- |
| `Cargo.toml` | `version` under `[workspace.package]` |
| `Cargo.lock` | run `cargo check --workspace` after changing `Cargo.toml`; it updates the five `pinakin-*` entries |
| `app/src-tauri/tauri.conf.json` | `"version"` |
| `packaging/rpm/pinakin.spec` | `Version:`, and a new entry at the top of `%changelog`, ending in `- VERSION-1` |
| `packaging/arch/PKGBUILD` | `pkgver=` |
| `packaging/release/notes.md` | "Changes in this release", and "Known limits" against [release-checklist.md](release-checklist.md) |
| `README.md` | the version in the status line and in every install command; the links work once the release is published |

Keep `Release: 1` in the spec and `pkgrel=1` in the PKGBUILD; the .deb's
revision follows the spec. A fix to the packages alone still gets a new
version, since a tag can't be moved once its release is published.

Also check which Fedora releases are supported, at
<https://bodhi.fedoraproject.org/releases/?state=current>. If it has
changed, update the list in four places: the matrix in
`.github/workflows/packages.yml`, the list at the top of
`packaging/release/assemble.sh`, the table in [install.md](install.md),
and the install commands in the README. The same goes for a new Ubuntu LTS
or Debian stable.

## 2. Check

```sh
packaging/check-version.sh v0.1.0
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

Open a pull request with the bump. CI and Packages run on it; both must
pass. Before merging, you can run the whole release workflow as a dry run
from the branch. It builds and tests everything the same way, but makes no
attestation and no release, and keeps the files as an artifact of the run:

```sh
gh workflow run release.yml --ref BRANCH -f tag=v0.1.0
gh run list --workflow release.yml --limit 1        # the run's id
gh run watch RUN_ID
gh run download RUN_ID --name release-v0.1.0 --dir dry-run
```

`dry-run/notes.md` is what the release page will say, and `dry-run/assets/`
holds every file. Install the package for your distro from there and go
through the session checks in [release-checklist.md](release-checklist.md):
CI can't test capture, since a container has no screen. Write the results
in the checklist.

Then merge the pull request.

## 3. Tag

```sh
git switch main
git pull
packaging/check-version.sh v0.1.0
git tag -a v0.1.0 -m "Pinakin 0.1.0"
git push origin v0.1.0
```

Watch the run with `gh run watch` or in the Actions tab. It takes about as
long as the Packages workflow, around 15 minutes.

If a check fails before the draft is made, fix it on `main` and move the
tag to the fixed commit. This is safe only while nothing is published:

```sh
git push --delete origin v0.1.0
git tag -d v0.1.0
# fix, merge, then tag again as above
```

If the last job fails after it made the draft, delete the draft and re-run
the failed jobs. The workflow never changes a release that exists already.

```sh
gh release delete v0.1.0 --yes      # deletes the draft, keeps the tag
gh run rerun RUN_ID --failed
```

## 4. Review the draft

```sh
gh release view v0.1.0
gh release download v0.1.0 --dir ~/pinakin-v0.1.0
cd ~/pinakin-v0.1.0
sha256sum --check SHA256SUMS
gh attestation verify pinakin-0.1.0.tar.gz --repo youngoat911/pinakin \
  --signer-workflow youngoat911/pinakin/.github/workflows/release.yml
```

- There are 11 files: 8 packages, the tarball, the PKGBUILD and
  `SHA256SUMS`.
- Every sum is OK, and the attestation verifies.
- Install your distro's package and run the session checks, if you didn't
  on the dry run's files.
- Edit the notes on the release page if needed: the changes, and the
  known limits.

## 5. Publish

On the release page, choose **Publish release**, or:

```sh
gh release edit v0.1.0 --draft=false --latest
```

Then check that every link in the notes works:

```sh
for f in $(gh release view v0.1.0 --json assets --jq '.assets[].name'); do
  curl -fsSLI -o /dev/null -w "%{http_code} $f\n" "https://github.com/youngoat911/pinakin/releases/download/v0.1.0/$f"
done
```

Each line should start with 200. Then update the AUR and COPR, below.

## The AUR

The AUR package `pinakin` builds from the release's source tarball. Its
files are the release's `PKGBUILD`, its `.SRCINFO`, and a `LICENSE` (0BSD)
for the files in the AUR repository, which the AUR submission guidelines
encourage. It has not been submitted yet.

**Once, with your account:**

1. Make an account at <https://aur.archlinux.org/register>.
2. Make an SSH key for the AUR only: `ssh-keygen -f ~/.ssh/aur`.
3. Paste the contents of `~/.ssh/aur.pub` into your profile on the AUR,
   under My Account.
4. Add this to `~/.ssh/config`:

   ```
   Host aur.archlinux.org
     IdentityFile ~/.ssh/aur
     User aur
   ```

5. Clone the package's repository. It doesn't exist yet, so git warns that
   it is empty; that is expected:

   ```sh
   git -c init.defaultBranch=master clone ssh://aur@aur.archlinux.org/pinakin.git ~/aur-pinakin
   ```

**For each release, after publishing:**

```sh
packaging/aur/prepare.sh 0.1.0 ~/aur-pinakin
cd ~/aur-pinakin
git add PKGBUILD .SRCINFO LICENSE
git commit -m "Update to 0.1.0-1"
git push
```

`prepare.sh` downloads the release's PKGBUILD, writes `.SRCINFO` with
`makepkg --printsrcinfo` (in an Arch container when you aren't on Arch),
and runs namcap. The AUR accepts pushes to `master` only, and every commit
must include `.SRCINFO`. Your commits there carry your git name and email.
The PKGBUILD's `# Maintainer:` line writes the email as "at" and "dot", as
the guidelines ask.

## COPR

COPR builds rpms for Fedora and openSUSE from the tag and hosts them as a
repository, so users get updates with `dnf` or `zypper`. The setup is in
the repository: `.copr/Makefile` makes the source rpm with
`packaging/rpm/make-srpm.sh`, which adds every crate to it, because COPR's
builders have no network (D108). It has not been set up yet.

**Once, with your account:**

1. Make a Fedora account at <https://accounts.fedoraproject.org>, and log
   in at <https://copr.fedorainfracloud.org> with it.
2. Open <https://copr.fedorainfracloud.org/api/> and copy the token it shows
   into `~/.config/copr`.
3. Install the client and make the project, with Fedora and openSUSE:

   ```sh
   sudo dnf install copr-cli
   copr-cli create pinakin \
     --chroot fedora-44-x86_64 --chroot fedora-45-x86_64 \
     --chroot opensuse-tumbleweed-x86_64 --chroot opensuse-leap-16.0-x86_64 \
     --description "Screenshots and screen recordings for Wayland, for you and your AI agents" \
     --instructions "See https://github.com/youngoat911/pinakin/blob/main/docs/install.md"
   copr-cli add-package-scm pinakin --name pinakin \
     --clone-url https://github.com/youngoat911/pinakin.git \
     --method make_srpm --spec packaging/rpm/pinakin.spec
   ```

**For each release, after publishing:**

```sh
copr-cli buildscm pinakin --clone-url https://github.com/youngoat911/pinakin.git \
  --commit v0.1.0 --method make_srpm --spec packaging/rpm/pinakin.spec
```

Fedora users then install with `sudo dnf copr enable FAS_NAME/pinakin` and
`sudo dnf install pinakin`, where FAS_NAME is your Fedora account name. For
openSUSE, the project's page lists a `.repo` file for each chroot, to add
with `sudo zypper addrepo URL`. When Fedora 46 comes out, give the project its
chroot; `--chroot` replaces the list, so name every one:

```sh
copr-cli modify pinakin --chroot fedora-45-x86_64 --chroot fedora-46-x86_64 \
  --chroot opensuse-tumbleweed-x86_64 --chroot opensuse-leap-16.0-x86_64
```

COPR can also build from a GitHub webhook, but with GitHub's default events
it rebuilds on every push, not only on tags; one command per release is
simpler.

## Later: a signed apt repository

Not built. [apt-repository.md](apt-repository.md) is a proposal.
