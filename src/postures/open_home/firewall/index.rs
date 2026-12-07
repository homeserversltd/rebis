use crate::armament::{self, Armament, StepResult};

pub struct OpenHomeFirewall;

impl Armament for OpenHomeFirewall {
    fn name(&self) -> &'static str {
        "allow-native-lan"
    }
    fn dimension(&self) -> &'static str {
        "firewall"
    }
    fn command_shape(&self) -> &'static str {
        "nft: remove inet rebis_armored if present"
    }
    fn verify_shape(&self) -> &'static str {
        "inet rebis_armored absent; Tailscale left untouched"
    }
    fn apply_live(&self) -> StepResult {
        armament::apply_open_home_nftables()
    }
}

pub fn armament() -> Box<dyn Armament> {
    Box::new(OpenHomeFirewall)
}
