# Three independent Linux terminal clients

The goal was to check whether three divergent edits survive a sequence
of deliveries while the clients are in different states. Each client
uses the packaged static executable, a private pseudoterminal and its
own synthetic database, home and recovery state. A controller relays
only encrypted fixture revisions over pipes or SSH.

## Results

- [x] Verified the executable digest and ran all nine terminal test groups
      on three native x86-64 VMs running Debian 13, Ubuntu 24.04 and
      Ubuntu 26.04. Each ran under an unprivileged user.
- [x] Rotated all three roles so each guest ran once open, once locked
      and once closed. Each added a different entry before any exchange.
      Each received the next guest's file. The locked client tried a wrong
      password first and left the replacement unchanged. All clients
      merged their two revisions and retained both originals in backups.
- [x] Delivered another client's merged pair twice as conflict copies
      together with a stale revision and a truncated file. The clients
      warned, preserved every sibling and included each addition exactly once.
- [x] Distributed one complete revision to all clients with a stale
      sibling still present. Two unlocks left that revision byte-identical
      everywhere. This checks replay after a common revision is delivered.
      Independently encrypted files need not be byte-identical.

The test controls the order of delivery. It does not involve a cloud storage
account. Keep the [two-device OneDrive tests](../../LINUX-MANUAL-TESTS.md#onedrive-and-late-changes)
for real provider conflicts, offline synchronization and version history.

## Reproduce

For CI or a single Linux machine, use the [local command](../../LINUX-TERMINAL.md#build-and-reproduce).
For separate machines, configure three trusted SSH aliases with noninteractive
access to disposable accounts. On each host prepare a Python virtual environment
at `~/.venv-linux`. Under `~/kpz-lab`, place the matching static executable
as `kpz`, the worker at `tools/linux/test-terminal.py` and the six synthetic
fixture files listed by its `configure` function under `tests/fixtures`.
From the project directory on the controller, run with its virtual environment
active and replace the example aliases.

```sh
nice -n 19 python tools/linux/test-replicas.py --ssh client-a client-b client-c
```

Rotate the aliases twice more for full coverage. Use `--ssh-config FILE`
for a dedicated SSH configuration. The harness provisions no infrastructure
and sends no provider credentials. Remove the staged test files or dispose
of the hosts when finished.
