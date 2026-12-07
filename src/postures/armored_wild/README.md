# Side B: armored-wild

`armored-wild` is Side B, the masculine HomeTV network posture.

1. `prove-secure-membrane` confirms Tailscale is already running. A refusal leaves the firewall unchanged.
2. `deny-native-egress` installs the Rebis nftables policy in one update and confirms that the table exists and Tailscale is still running.
