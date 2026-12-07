pub mod armored_wild;
pub mod open_home;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Posture {
    OpenHome,
    ArmoredWild,
}

#[derive(Clone, Debug)]
pub struct Step {
    pub name: &'static str,
    pub dimension: &'static str,
    pub command_shape: &'static str,
    pub verify: &'static str,
}

impl Posture {
    pub fn canonical(self) -> &'static str {
        match self {
            Self::OpenHome => open_home::CANONICAL_NAME,
            Self::ArmoredWild => armored_wild::CANONICAL_NAME,
        }
    }

    pub fn display(self) -> &'static str {
        match self {
            Self::OpenHome => "LOCAL",
            Self::ArmoredWild => "ARMORED",
        }
    }

    pub fn css_class(self) -> &'static str {
        match self {
            Self::OpenHome => "local",
            Self::ArmoredWild => "armored",
        }
    }

    pub fn human(self) -> &'static str {
        match self {
            Self::OpenHome => "feminine/local/open-home",
            Self::ArmoredWild => "masculine/armored-wild",
        }
    }

    pub fn side(self) -> &'static str {
        match self {
            Self::OpenHome => open_home::SIDE,
            Self::ArmoredWild => armored_wild::SIDE,
        }
    }

    pub fn archetype(self) -> &'static str {
        match self {
            Self::OpenHome => open_home::ARCHETYPE,
            Self::ArmoredWild => armored_wild::ARCHETYPE,
        }
    }

    pub fn opposite(self) -> Self {
        match self {
            Self::OpenHome => Self::ArmoredWild,
            Self::ArmoredWild => Self::OpenHome,
        }
    }
}

pub fn parse(value: &str) -> Result<Posture, String> {
    match value {
        "open-home" | "open" | "home" | "feminine" | "local" => Ok(Posture::OpenHome),
        "armored-wild" | "armored" | "armor" | "wild" | "masculine" | "closed" | "closed-off" => {
            Ok(Posture::ArmoredWild)
        }
        other => Err(format!(
            "unknown posture {other:?}; expected local/open-home or armored/armored-wild"
        )),
    }
}

pub fn children_for(posture: Posture) -> Vec<Box<dyn crate::armament::Armament>> {
    match posture {
        Posture::OpenHome => open_home::children(),
        Posture::ArmoredWild => armored_wild::children(),
    }
}

pub fn registered_postures() -> &'static [Posture] {
    &[Posture::OpenHome, Posture::ArmoredWild]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn side_a_and_side_b_are_registered_in_order() {
        let names = registered_postures()
            .iter()
            .map(|posture| posture.canonical())
            .collect::<Vec<_>>();
        assert_eq!(names, vec!["open-home", "armored-wild"]);
    }

    #[test]
    fn aliases_parse_to_two_canonical_postures() {
        assert_eq!(parse("feminine").unwrap(), Posture::OpenHome);
        assert_eq!(parse("local").unwrap(), Posture::OpenHome);
        assert_eq!(parse("masculine").unwrap(), Posture::ArmoredWild);
        assert_eq!(parse("armored").unwrap(), Posture::ArmoredWild);
        assert!(parse(&format!("{}-{}", "lab", "lock")).is_err());
        assert!(parse("open-home-pending-check-in").is_err());
    }
}
