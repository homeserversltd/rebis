use crate::armament::{dns, Armament, StepResult};

pub struct ArmoredDns;

impl Armament for ArmoredDns {
    fn name(&self) -> &'static str {
        "pin-tailscale-dns"
    }
    fn dimension(&self) -> &'static str {
        "dns"
    }
    fn command_shape(&self) -> &'static str {
        "resolvectl: clear native DNS defaults and domains; pin tailscale0 as default with ~."
    }
    fn verify_shape(&self) -> &'static str {
        "resolver unavailable (skip), or tailscale0 default with ~. and active native defaults disabled and domains empty"
    }
    fn apply_live(&self) -> StepResult {
        dns::apply(dns::Policy::Armored)
    }
}

pub fn armament() -> Box<dyn Armament> {
    Box::new(ArmoredDns)
}
