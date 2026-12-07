# Rebis Waybar contract

Waybar module:

```jsonc
"custom/land-guard": {
  "exec": "/usr/local/bin/rebis status",
  "return-type": "json",
  "interval": 5,
  "format": "{}",
  "on-click": "/usr/local/bin/rebis toggle",
  "on-click-right": "/usr/local/bin/rebis receipt",
  "tooltip": true
}
```

Display states:

- `LOCAL`: green; feminine/open-home local posture.
- `ARMORED`: red; masculine/armored-wild posture. The firewall allows egress on `tailscale0`, plus established and related flows, loopback, IPv6 link-local traffic, and DHCP. Other outbound traffic is rejected.

There is no third Rebis posture. If Tailscale is not ready, an armored request leaves the firewall unchanged and reports `failed_dimension: "secure-membrane"`. `tailscale_running` reports Tailscale readiness separately from the observed firewall posture.

The widget reads runtime table truth plus the last-cast receipt. If the runtime table disappeared after reboot while the last successful cast was armored, status remains live-truth `LOCAL` and reports `replay_needed:true`; startup must run `rebis boot` to replay the last-cast posture. The current receipt path is configurable with `REBIS_STATE_DIR` and defaults to `/var/lib/rebis/receipts/latest.json`.
