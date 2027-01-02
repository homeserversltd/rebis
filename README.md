![Rebis — Fail-closed network posture for appliances on the road](assets/hero.png)

# Rebis

**Take your HomeTV on the road without trusting hotel Wi-Fi.** Rebis is a Rust command-line program that selects and observes one of two network postures: `open-home` for ordinary connectivity and `armored-wild` for Tailscale containment.

## Why Rebis exists

Most VPN clients fail the wrong way: the tunnel drops, the tray icon turns gray, and the machine quietly dumps every packet onto whatever public network is underneath it.

Rebis uses one nftables table, `inet rebis_armored`. Both chains default to drop, and the `output` chain explicitly rejects traffic outside the declared exceptions. An interactive request to arm won't change the firewall if Tailscale is not ready. At boot, when replaying a saved `armored-wild` cast, Rebis installs and verifies the firewall before checking Tailscale readiness. If that check fails, the firewall stays in place, DNS is not changed, and boot replay reports a failure so it can be retried.

## How an interactive switch works

![How Rebis switches posture: Check, Arm, Verify, Fail Closed](assets/how-it-works.png)

1. **Check** — Verify `tailscaled.service`, the `tailscale0` interface, and `BackendState: Running` from `tailscale status --json`.
2. **Arm** — Replace `table inet rebis_armored` in one nftables transaction, verify its chains and rules, and recheck Tailscale readiness.
3. **Route DNS** — With active `systemd-resolved`, route default DNS through `tailscale0` and verify that active native links no longer supply defaults or routing domains. If `resolvectl` is missing or the resolver is inactive, skip the DNS step.
4. **Read the receipt** — A failure names the step that could not be verified. A DNS failure after arming does not remove the firewall table.

## Two declared postures

- **`open-home`** — Removes the Rebis table without touching other tables and restores native default DNS when the resolver is active. It does not start or stop Tailscale.
- **`armored-wild`** — Requires Tailscale readiness, installs the [input and output policy](src/postures/armored_wild/firewall/README.md), then applies the [armored DNS policy](src/postures/armored_wild/README.md).

Rebis does not enroll or connect Tailscale for you. Pass the posture name as the command to select it explicitly. To lift the firewall restriction, run `rebis open-home` and read the receipt.

## Quick look

```bash
# Inspect live posture, last cast, replay state, and Tailscale status as JSON
rebis status

# Preview the ordered steps without changing the firewall or DNS
rebis plan armored-wild

# Flip between open-home and armored-wild
rebis toggle

# Read the latest transition receipt or replay the last cast after boot
rebis receipt
rebis boot
```

Rebis stores the last cast and latest transition in `/var/lib/rebis/rebis.sqlite3` by default (override with `--state-dir PATH` or `REBIS_STATE_DIR`). Read-only commands do not create the database. Use `rebis schema [ID]` to inspect the embedded schema, or `rebis alkahest` to send one command envelope on standard input. Build from source with:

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
