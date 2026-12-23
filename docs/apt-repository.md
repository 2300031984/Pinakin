# Proposal: a signed apt repository

**Status: a proposal, not built (D110).** Today Debian and Ubuntu users
download a .deb from the release page, and it never updates. A repository
would let `apt upgrade` update Pinakin, and apt would check a signature on
everything it downloads.

## What users would run

Once, to trust the key and add the repository (Debian 13 shown; Ubuntu
would use `noble` or `resolute`):

```sh
sudo install -d /etc/apt/keyrings
wget -qO- https://youngoat911.github.io/pinakin/apt/pinakin.asc \
  | sudo gpg --dearmor -o /etc/apt/keyrings/pinakin.gpg
sudo tee /etc/apt/sources.list.d/pinakin.sources <<'EOF'
Types: deb
URIs: https://youngoat911.github.io/pinakin/apt
Suites: trixie
Components: main
Architectures: amd64
Signed-By: /etc/apt/keyrings/pinakin.gpg
EOF
sudo apt update && sudo apt install pinakin
```

This is the deb822 format that Debian 13 and Ubuntu 24.04 and 26.04 use for
their own sources (`/etc/apt/sources.list.d/*.sources`), and all three have
`/etc/apt/keyrings`. `Signed-By` ties the key to this repository only, so
it can't vouch for packages from Debian or Ubuntu.

## How it would work

- **One suite per release** (`trixie`, `noble`, `resolute`), each holding
  the .deb built for it (D102). The same version gets a different .deb per
  suite, which is why the versions end in `+deb13`, `+ubuntu24.04` and
  `+ubuntu26.04`.
- **The tool:** reprepro or aptly; both are packaged in Debian 13 and Ubuntu
  24.04 and 26.04. reprepro keeps one folder that it signs and that can be
  copied anywhere; aptly has snapshots and its own database. reprepro is
  the simpler fit for a few packages.
- **Hosting:** GitHub Pages on a `gh-pages` branch, or any static web host.
  The repository is static files: `dists/` with the signed `InRelease` and
  `Release.gpg`, and `pool/` with the .debs. Pages has size limits, so keep
  only the last few versions.
- **Updating it:** a job in the release workflow, after a person publishes
  the release (the `release: published` event). It downloads the .debs
  from the release, adds them with reprepro, signs, and pushes to
  `gh-pages`. It would need `contents: write` for that branch only, so it
  should be its own workflow.

## The key

- A new OpenPGP key used only to sign this repository, with an expiry date
  (2 years, say) so a lost key stops being trusted on its own.
- The private key lives in a GitHub Actions secret, in an environment that
  only the publishing workflow can use, and that needs your approval to
  run. A copy, protected by a passphrase, stays offline with you.
- Publish the fingerprint in the README and in each release's notes, so
  users can check the key they download.
- Before the key expires: extend it (and publish the updated public key),
  or make a new key, sign with both for a while, then drop the old one.
- If the key leaks: revoke it, publish the revocation, make a new key, and
  tell users to replace the file in `/etc/apt/keyrings`.

## Open questions

- Which address the repository lives at: `youngoat911.github.io/pinakin`
  above is a placeholder, until the Pages site is set up.
- Whether to also sign the rpms. COPR (D108) signs its own repository, so
  Fedora and openSUSE users would get updates and signatures from there.
- Whether a repository is worth running before there are more users: the
  AUR and COPR already cover Arch, Fedora and openSUSE.
