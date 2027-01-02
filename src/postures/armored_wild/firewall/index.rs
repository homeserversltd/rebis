use crate::armament::{self, Armament, StepResult};

pub struct ArmoredWildFirewall {
    armor_first: bool,
}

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
        if self.armor_first {
            "inet rebis_armored structure verified; Tailscale readiness is checked separately"
        } else {
            "inet rebis_armored structure verified and Tailscale still running"
        }
    }
    fn apply_live(&self) -> StepResult {
        armament::apply_armored_nftables(self.armor_first)
    }
}

pub fn armament(armor_first: bool) -> Box<dyn Armament> {
    Box::new(ArmoredWildFirewall { armor_first })
}
