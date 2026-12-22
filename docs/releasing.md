# Releasing

For the maintainer.

## Going public, once

1. Settle what the README promises. The right-hand column in
   [What has been tested](hardware.md#what-has-been-tested) is what a first user
   will hit.
2. Run the Release workflow by hand from the Actions tab. It builds the archives
   and publishes nothing.
3. Make the repository public, and look over the history first: it goes public
   too, author addresses included.
4. Turn on private vulnerability reporting in the repository's security
   settings. `SECURITY.md` and the issue forms link to it, and it is only there
   for public repositories.
5. Create a `tested` label. The issue form uses it, and GitHub skips labels that
   do not exist.
6. Add topics, such as `fender`, `tone-master-pro`, `guitar`, `mcp` and
   `mcp-server`.
7. Follow the README's install steps on a computer that has never had bintmp.

## Every release

1. Set `version` in `Cargo.toml`, and run `cargo check` so that `Cargo.lock`
   follows.
2. In `CHANGELOG.md`, rename `Unreleased` to the version and the date, like
   `## 0.1.0 (2027-01-15)`. That section becomes the release notes.
3. Commit, then tag and push:

   ```sh
   git tag v0.1.0
   git push origin main v0.1.0
   ```

The tag builds one download each for Mac, Windows and Linux, starts each on its
own system, and publishes them with checksums. The README links to the latest
ones by name, so do not rename them.
It is refused when the tag, `Cargo.toml` and the changelog disagree, or when a
library has a licence that `about.toml` does not list.

The programs are not signed. macOS blocks one that was downloaded with a
browser, which is why the README downloads it in Terminal, and Windows can warn
about one that is opened by hand. Signing for the Mac takes a paid Apple
Developer account.
