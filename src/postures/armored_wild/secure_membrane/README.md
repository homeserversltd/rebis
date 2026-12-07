# prove-secure-membrane

Check that `tailscaled.service` is active, `tailscale0` exists, and the top-level `BackendState` from `tailscale status --json` is `Running`. This armament only observes. If any check fails, Rebis refuses armor before changing the firewall.
