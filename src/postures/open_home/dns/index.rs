use crate::armament::{dns, Armament, StepResult};

pub struct OpenDns;

impl Armament for OpenDns {
    fn name(&self) -> &'static str {
        "restore-native-dns"
    }
    fn dimension(&self) -> &'static str {
        "dns"
    }
    fn command_shape(&self) -> &'static str {
        "resolvectl: remove tailscale0 default and ~.; reapply active native links with nmcli when available and restore native defaults"
    }
    fn verify_shape(&self) -> &'static str {
        "resolver unavailable (skip), or active native defaults enabled and tailscale0 absent or non-default without ~."
    }
    fn apply_live(&self) -> StepResult {
        dns::apply(dns::Policy::Open)
    }
}

pub fn armament() -> Box<dyn Armament> {
    Box::new(OpenDns)
}
