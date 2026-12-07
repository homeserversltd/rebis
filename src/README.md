# Rebis Rust core band

This root band is the Rust implementation face for Rebis.

The root keeps the CLI, receipt, and state machinery thin. Posture-specific technology belongs below the ordered child spine:

```text
postures/
  open_home/      # Side A / feminine / open-home
  armored_wild/   # Side B / masculine / armored-wild
```

Future armaments should enter the side band they serve first, then be hoisted into the shared CLI/receipt path only after the side contract is clear.
