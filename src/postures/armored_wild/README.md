# Side B: armored-wild

`armored-wild` is Side B, the masculine HomeTV network posture. Interactive transitions run these steps in order. Armored boot replay reverses the first two steps: it verifies the firewall first, then checks readiness, and does not reach DNS if readiness fails.

1. `prove-secure-membrane` confirms Tailscale is already running without changing the firewall.
2. `deny-native-egress` replaces the single `table inet rebis_armored` with its `output` and `input` chains in one nftables transaction and verifies the chains and rules. In an interactive transition it also rechecks Tailscale readiness.
3. `pin-tailscale-dns` disables DNS default routing and clears routing domains on active native interfaces, sets `tailscale0` as a DNS default with catch-all `~.`, and reads those settings back. It skips if `resolvectl` is missing or `systemd-resolved` is inactive. A DNS refusal after firewall installation leaves the firewall in place.
