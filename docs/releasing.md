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

The tag builds archives for both kinds of Mac and publishes them with checksums.
It is refused when the tag, `Cargo.toml` and the changelog disagree, or when a
library has a licence that `about.toml` does not list.

The programs are not signed or notarized, so macOS blocks one that was
downloaded with a browser. That is why the README installs from source.
Mention it in the README if the archives become the main way in.
