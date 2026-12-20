# 1.0 source privacy review

The goal was to check every version reachable from the proposed source release
and the independent website, including deleted files. Publication requires
separate approval.

## Scope and results

- [x] Reviewed 191 unpublished commits, the public licence commit and both
  website commits. There were no tags. Checked 445 distinct paths and 1,571
  distinct file contents before adding the new safeguards. Checked author and
  committer metadata against the existing public pseudonym.
- [x] Checked messages, paths, source, tests, documentation, website content,
  configuration and workflows for personal details, credentials, signing data,
  identifying links and local paths. Kept required attribution and the approved
  donation links under D26. These links can connect the project to public accounts.
- [x] Checked all 11 distinct PNG files and their metadata. Matched the database
  and key fixtures to the manifest. Used the documented test credentials to
  inspect the 24 valid KDBX samples and the legacy sample in memory, including
  protected values. The remaining two samples test invalid inputs.
- [x] Replaced unrelated project references and temporary worktree identifiers.
  Updated historical commit references. Compared 53,895 file entries across
  the old and new histories. Only Markdown changed within those snapshots.
  Preserved all 23 merges, file modes, identities and commit instants.
- [x] Checked the rewritten commits with the privacy hooks. Kept the original
  history and revision mapping in private local Git storage. Git metadata uses
  UTC. Tracking entries retain the project clock and epoch required by the
  project, so their time offset can still be inferred.
- [x] Confirmed that the earlier internal Mac export carried a build path in
  the app and extension. Built a new universal archive and checked the app,
  extension and proxy. Checked both available Windows preview executables for
  private paths and absolute debug references. Neither preview is a 1.0 package.
- [x] Tested website output against the previous offline build. Restrict the
  site to approved inputs and Windows workflow uploads to release file patterns.

## Repeat at release

1. Check the actual destination, proposed branch and tag, tagger, messages and
   author identities. Review each new commit and intermediate file version.
   Run `tools/privacy-check.sh --range origin/main..main` against the intended
   base. Keep private backups, local configuration and old history out of the push.
2. Verify the [Mac export](../mac-release.md) and [Windows packages](../windows-release.md)
   built from the release revision. Check the actual downloadable files, signing
   metadata, screenshots and embedded resources. Keep test logs and symbols private.
3. Check the rendered [website](../../WEBSITE.md), seller disclosure and support
   route. Review any new funding destinations separately. Publish only the
   reviewed refs and files after approval.
