# deny-native-egress

After Tailscale preflight, replace the single `table inet rebis_armored` atomically with two filter chains:

- `output` allows established/related flows, loopback, IPv6 link-local destinations, DHCP UDP 67/68, `tailscale0`, and Tailscale-marked underlay traffic. It rejects other output.
- `input` allows loopback, established/related flows, `tailscale0`, UDP destination ports 41641 and 68, and IPv6 ICMP. It drops other input. Rebis does not install a forwarding chain.

This armament verifies table presence and Tailscale readiness before the separate DNS armament runs.
