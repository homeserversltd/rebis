# deny-native-egress

After the Tailscale preflight, replace `table inet rebis_armored` atomically with an output chain that accepts established/related, loopback, IPv6 link-local, DHCP, and `tailscale0`, then rejects all other output. Read back the table and Tailscale readiness before returning success.
