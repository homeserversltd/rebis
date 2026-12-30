![Rebis — Fail-closed network posture for appliances on the road](assets/hero.png)

# Rebis

**Take your HomeTV on the road without trusting hotel Wi-Fi.** Rebis is a single, zero-dependency Rust binary (`rebis`) that holds an appliance in one of two declared network postures — open at home, or locked to Tailscale everywhere else — and never falls back to direct traffic in silence.

## Why Rebis exists

Most VPN clients fail the wrong way: the tunnel drops, the tray icon turns gray, and the machine quietly dumps every packet onto whatever public network is underneath it.

Rebis puts the firewall in charge instead. In armored mode, an `nftables` kill-switch membrane (`table inet rebis_armored`) allows established flows, loopback, IPv6 link-local, DHCP, and `tailscale0`, and rejects everything else. If Tailscale is not running, Rebis refuses before touching the firewall — and on reboot, a failed armored replay keeps the armored intent until the tunnel is back or you explicitly switch to `open-home`.

## How it works

![How Rebis switches posture: Check, Arm, Verify, Fail Closed](assets/how-it-works.png)

1. **Check** — Verify `tailscaled.service`, the `tailscale0` interface, and `BackendState: Running` from `tailscale status --json`.
2. **Arm** — Load `table inet rebis_armored` through `nft` (directly as root, or `sudo -n nft` for non-root callers).
3. **Verify** — Confirm the firewall table and Tailscale readiness are actually live.
4. **Fail closed** — Block traffic if the check fails; never drop silently onto open Wi-Fi.

## Two declared postures

- **`open-home`** (`local`) — Removes only `table inet rebis_armored`. Works on any network, leaves other firewall tables untouched, and never starts, stops, or reconfigures Tailscale.
- **`armored-wild`** (`armored`) — Requires a running Tailscale interface, loads the `nftables` kill-switch membrane, and rejects all outbound traffic outside `tailscale0` (plus established/related flows, loopback, IPv6 link-local, and DHCP UDP 67/68).

Rebis does not enroll or connect Tailscale for you; `rebis local` is always the explicit way to lift the armored membrane.

## Quick look

```bash
# Inspect live posture, last cast, replay state, and Tailscale status as JSON
rebis status

# Preview the ordered steps without changing the firewall
rebis plan armored

# Switch posture or flip between open-home and armored-wild
rebis armored
rebis local
rebis toggle

# Read the latest transition receipt or replay the last cast after boot
rebis receipt
rebis boot
```

Rebis stores the last cast and latest transition in `/var/lib/rebis/rebis.sqlite3` by default (override with `--state-dir PATH` or `REBIS_STATE_DIR`). Until a cast is recorded in SQLite, Rebis can read the old `receipts/latest.json` without modifying it. Read-only commands do not create the database. Use `rebis schema [ID]` to inspect the embedded schema, or `rebis alkahest` to send one command envelope on standard input. Build from source with:

```bash
cargo build --release --locked
# -> target/release/rebis
```

## Part of the Sovereign 3

Rebis is the travel-posture engine of the **Sovereign 3** appliance suite from **HOMESERVER LLC**:

- **[Coronatio](https://github.com/HOMESERVERSLTD/coronatio)** — The Rust front-door portal for your house
- **[Harmonia](https://github.com/HOMESERVERSLTD/harmonia)** — Self-healing updates for appliances you own
- **[Caduceus](https://github.com/HOMESERVERSLTD/caduceus)** — One verified control plane across web, CLI, and desktop
- **[Keyman](https://github.com/HOMESERVERSLTD/keyman)** — Local-only credential vault with zero cloud accounts
- **[Noesis](https://github.com/HOMESERVERSLTD/noesis)** — Private AI workbench running on your own hardware
- **[Rebis](https://github.com/HOMESERVERSLTD/rebis)** — Fail-closed network posture for appliances on the road

Learn more at **[arpaservers.com](https://arpaservers.com)**.

## License

Rebis is licensed under the **Business Source License 1.1** (BSL 1.1), converting automatically to **GNU AGPL v3.0** three years from each release date. See [license](license) for the full terms, or contact `owner@arpaservers.com` for commercial licensing.
