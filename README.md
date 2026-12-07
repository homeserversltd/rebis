# Rebis

`rebus` is HomeTV's two-posture network engine. It is a single Rust binary with no external Cargo dependencies.

- `armored-wild` (`armored`, `masculine`) requires an active `tailscaled.service`, a `tailscale0` interface, and `BackendState: Running` from `tailscale status --json`. If Tailscale is not ready, Rebis refuses before changing the firewall. Otherwise it installs `table inet rebis_armored` and confirms the table and Tailscale readiness. The output chain allows established and related flows, loopback, IPv6 link-local destinations, DHCP (UDP 67/68), and traffic on `tailscale0`. It rejects all other output.
- `open-home` (`local`, `feminine`) removes only `table inet rebis_armored`. It works on any network, leaves other firewall tables intact, and does not start, stop, or reconfigure Tailscale.

Rebis does not enroll or connect Tailscale for the owner. Readiness is not a reachability probe or a guarantee that a tunnel will reconnect after an uplink change. `rebus local` is the way to remove Rebis's restriction.

`rebus status` prints JSON with the observed posture, the last cast, whether replay is needed, and `tailscale_running`. `rebus plan <local|armored|toggle>` shows the ordered armaments without applying them. `rebus toggle` selects the other posture, and `rebus receipt` reads the latest transition receipt.

`rebus boot` (also `rebus replay`) reapplies the last cast from `/var/lib/rebis/receipts/latest.json` by default. A failed armored replay preserves armored intent; `rebis-boot.service` retries on failure. Use `--state-dir PATH` to select a different state root. Rebis calls `nft` directly as root and uses `sudo -n nft` as a non-root caller.

Build with `cargo build --release --locked`; the binary is `target/release/rebus`.
