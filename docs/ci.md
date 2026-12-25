# Continuous integration

| Workflow | Runs on | Does |
| --- | --- | --- |
| `ci.yml` | Every push to `main`, and pull requests | Formatting, clippy and the tests on Linux and Windows, and a check with the oldest Rust that `Cargo.toml` promises |
| `release.yml` | A version tag, or by hand | The Linux and Windows downloads, in a draft release when there is a tag |

## Nothing runs on GitHub's Macs

GitHub can take longer to find a free Mac than it takes to build on one. When it
finds none within 15 minutes, it cancels the job, and the whole run counts as failed
although nothing is wrong with the code.

So everything for the Mac happens on the maintainer's own:

- **Before pushing:** run the commands in [Contributing](../CONTRIBUTING.md#building).
  A push says nothing about whether bintmp works on a Mac.
- **For a release:** `scripts/release-mac.sh` tests the tag, builds it for both kinds of
  Mac, and publishes the release. [Releasing](releasing.md) has the steps.

Do not add a `macos` runner to a workflow.
