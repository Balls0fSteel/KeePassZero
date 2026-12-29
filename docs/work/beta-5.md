# 1.0 Beta 5

A GitHub prerelease with the source, the Windows setup programs and portable files and both Android apps, and TestFlight 1.0 (13) for
Mac and iPhone from the same commit. Steps as for [Beta 4](done/beta-4.md). New: the setup programs, and the list that offers
the version to installed copies ([D46](../DECISIONS.md)).

**Goal:** Windows users get the fix for copied passwords that were never cleared from the clipboard. All earlier betas have that fault.

## Done locally

## Publishing (each step needs the owner's word)

1. [ ] Push `main` and wait for the hosted checks.
2. [ ] Run the Windows packaging workflow on that commit. It also runs `test-setup.ps1`, for the first time there. Its files are the ones to publish.
3. [ ] Tag the commit as `v1.0.0-beta.5` with a UTC date and make the prerelease. Compare the anonymous downloads with the prepared files.
4. [ ] Validate and upload 1.0 (13) for Mac and iPhone, add the testing notes and the internal group.
5. [ ] Refresh the website branch.
6. [ ] Sign `update.txt` with the owner's key and put it on the website, from this release on. No earlier version looks for it: it first
   matters for the version after Beta 5.
7. [ ] Update `PLAN.md` and move this file to `done/`.
