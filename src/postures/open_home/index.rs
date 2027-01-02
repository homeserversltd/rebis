use super::dns;
use super::firewall;
use crate::armament::Armament;

pub const CANONICAL_NAME: &str = "open-home";
pub const SIDE: &str = "side-a";
pub const ARCHETYPE: &str = "feminine";
pub const MEANING: &str = "Open-home removes the Rebis firewall restriction without changing Tailscale state.";

pub fn children() -> Vec<Box<dyn Armament>> {
    vec![firewall::armament(), dns::armament()]
}

pub fn rollback_result(ok: bool) -> &'static str {
    if ok {
        "open-home removes only the Rebis-owned nftables table"
    } else {
        "open-home restore failed; inspect receipt before changing posture again"
    }
}
