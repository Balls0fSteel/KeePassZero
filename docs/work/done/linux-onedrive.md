# Linux OneDrive trials through UTM

The goal was to check the packaged clients against files managed by OneDrive.
Debian 13 and Ubuntu 26.04 ARM64 mounted a dedicated synthetic folder through
VirtFS (9p). Each guest kept its encrypted recovery state on its own disk.
The host ran one OneDrive client. The VMs exchanged revisions directly over
the mount, so elapsed time between guest writes and reads measures local
visibility only.

## Results

- [x] Both static CLIs saved a synthetic KDBX 4 database. The Mac reported
      uploads complete and sync active. KeePassXC independently read the edits.
- [x] Both AppImages under Xvfb and both terminal editors in private PTYs
      saved a local entry. The other guest then delivered a divergent primary
      and a separately edited sibling with a recognized desktop suffix.
      Both changes merged automatically. The local backup matched the first
      save and the sibling's bytes stayed unchanged.
- [x] The peer replaced the primary while locked and again after quitting.
      The incoming revision stayed intact before authentication. The closed
      revision went through online-only mode and a host download before
      relaunch. On unlock, the editors reconciled from their private checkpoints.
      KeePassXC found all five expected entries once each. The terminal runs
      also checked that a second unlock left the file unchanged.
- [x] For each final file, check the provider's uploaded status, keep an
      independent reference, request eviction, confirm the dataless flag,
      read back on the Mac and compare every byte. Both guests verified the
      restored databases. An immediate eviction sometimes failed just after
      upload. Waiting for the provider to settle and retrying succeeded.
- [x] Both guests returned a temporary read error on an online-only baseline.
      CLI edits on online-only copies failed without changing their bytes.
      Reading on the Mac restored access in both guests.

OneDrive may serve downloads from its own cache. These checks cover provider
status and local eviction and restoration. Only [two independent clients](../../LINUX-MANUAL-TESTS.md#onedrive-and-late-changes)
can establish remote propagation, real conflict filenames and convergence.

## Reuse the test share

Keep the UTM share restricted to the disposable test folder. With VirtFS
already assigned, run the following in a guest after boot, using an empty
mount point. No startup or system mount configuration is required.

```sh
mkdir -p "$HOME/KeePassZero-Test"
mountpoint -q "$HOME/KeePassZero-Test" ||
  sudo mount -t 9p -o trans=virtio,version=9p2000.L,cache=none,msize=1048576,nodev,nosuid,noexec \
    share "$HOME/KeePassZero-Test"
```

Use the writable `Trial` subfolder. Copy the synthetic `Baseline.kdbx` to a
fresh name for each run. The share root can have a different owner from
the guest account. Run the editors as the normal guest user. Download
online-only files on the host first. To detach after closing the editors,
run `sudo umount "$HOME/KeePassZero-Test"` from outside the mount.
