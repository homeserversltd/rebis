use crate::armament::{self, Armament, StepResult};

pub struct ArmoredWildFirewall;

impl Armament for ArmoredWildFirewall {
    fn name(&self) -> &'static str {
        "deny-native-egress"
    }
    fn dimension(&self) -> &'static str {
        "firewall"
    }
    fn command_shape(&self) -> &'static str {
        "nft: install inet rebis_armored with tailscale0 and the declared output exceptions"
    }
    fn verify_shape(&self) -> &'static str {
        "inet rebis_armored present and Tailscale still running"
    }
    fn apply_live(&self) -> StepResult {
        armament::apply_armored_nftables()
    }
}

pub fn armament() -> Box<dyn Armament> {
    Box::new(ArmoredWildFirewall)
}
