use super::dns;
use super::firewall;
use super::secure_membrane;
use crate::armament::Armament;

pub const CANONICAL_NAME: &str = "armored-wild";
pub const SIDE: &str = "side-b";
pub const ARCHETYPE: &str = "masculine";
pub const MEANING: &str = "Armored-wild requires running Tailscale and restricts outbound traffic to tailscale0 and the declared firewall exceptions.";

pub fn children(armor_first: bool) -> Vec<Box<dyn Armament>> {
    let membrane = secure_membrane::armament(armor_first);
    let firewall = firewall::armament(armor_first);
    if armor_first {
        vec![firewall, membrane, dns::armament()]
    } else {
        vec![membrane, firewall, dns::armament()]
    }
}

pub fn rollback_result(ok: bool) -> &'static str {
    if ok {
        "run `rebis open-home` to remove the Rebis firewall restriction"
    } else {
        "armored posture not verified; inspect the failed step or run `rebis open-home` to remove the restriction"
    }
}
