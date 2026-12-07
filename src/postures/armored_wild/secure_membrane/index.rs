use crate::armament::{self, Armament, StepResult};

pub struct ArmoredWildSecureMembrane;

impl Armament for ArmoredWildSecureMembrane {
    fn name(&self) -> &'static str {
        "prove-secure-membrane"
    }
    fn dimension(&self) -> &'static str {
        "secure-membrane"
    }
    fn command_shape(&self) -> &'static str {
        "observe tailscaled.service, tailscale0, and tailscale status --json before changing nftables"
    }
    fn verify_shape(&self) -> &'static str {
        "tailscaled.service active, tailscale0 present, and BackendState is Running"
    }
    fn apply_live(&self) -> StepResult {
        armament::prove_secure_membrane()
    }
}

pub fn armament() -> Box<dyn Armament> {
    Box::new(ArmoredWildSecureMembrane)
}
