# Side A: open-home

`open-home` is Side A, the feminine HomeTV network posture. It does not require a local-network authority check or start or stop Tailscale.

1. **Firewall:** Remove `table inet rebis_armored` (both `output` and `input` chains) and verify that the table is absent.
2. **DNS:** When `systemd-resolved` is active and `resolvectl` is available, disable DNS default routing and remove the catch-all `~.` on `tailscale0` if present. Reapply active native links with NetworkManager when available (best effort), then enable and verify native DNS defaults. If the resolver is inactive or `resolvectl` is missing, skip the DNS step.
