use super::dns;
use super::firewall;
use super::secure_membrane;
use crate::armament::Armament;

pub const CANONICAL_NAME: &str = "armored-wild";
pub const SIDE: &str = "side-b";
pub const ARCHETYPE: &str = "masculine";
pub const MEANING: &str = "Armored-wild requires running Tailscale and restricts outbound traffic to tailscale0 and the declared firewall exceptions.";

pub fn children() -> Vec<Box<dyn Armament>> {
    vec![secure_membrane::armament(), firewall::armament(), dns::armament()]
}

pub fn rollback_result(ok: bool) -> &'static str {
    if ok {
        "run `rebis open-home` to remove the Rebis firewall restriction"
    } else {
        "armored posture not verified; inspect the failed step or run `rebis open-home` to remove the restriction"
    }
}
