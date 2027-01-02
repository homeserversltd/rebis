# deny-native-egress

Replace the single `table inet rebis_armored` atomically with two filter chains. Interactive transitions do this after Tailscale preflight; armored boot replay installs and verifies the table before checking Tailscale readiness.

- `output` defaults to drop and explicitly rejects other output. It allows loopback, IPv6 link-local destinations, DHCP UDP 67/68, `tailscale0`, and Tailscale-marked underlay traffic. The established/related rules are scoped to loopback, `tailscale0`, or the Tailscale mark.
- `input` allows loopback, established/related flows, `tailscale0`, UDP destination ports 41641 and 68, and IPv6 ICMP. It drops other input. Rebis does not install a forwarding chain.

This armament verifies the installed chains and rules. During boot replay the following secure-membrane armament owns the Tailscale readiness check. DNS runs only once both have passed.
