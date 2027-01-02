# Side B: armored-wild

`armored-wild` is Side B, the masculine HomeTV network posture.

1. `prove-secure-membrane` confirms Tailscale is already running. A refusal leaves the firewall unchanged.
2. `deny-native-egress` replaces the single `table inet rebis_armored` with its `output` and `input` chains in one nftables transaction. It verifies table presence and Tailscale readiness.
3. `pin-tailscale-dns` disables DNS default routing and clears routing domains on active native interfaces, sets `tailscale0` as a DNS default with catch-all `~.`, and reads those settings back. It skips if `resolvectl` is missing or `systemd-resolved` is inactive. A DNS refusal after firewall installation leaves the firewall in place.
