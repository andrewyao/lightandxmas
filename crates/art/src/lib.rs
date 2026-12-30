//! lightandxmas's art, which it installs into lightrender before it draws:
//! the people, the animals, and the scenery models. Native builds embed
//! them. The web client fetches them apart from the wasm, so its first page
//! shows before they arrive, and `install`s them before it makes a `Gpu`.
//!
//! `assets/props.bin` is grown by `examples/bake_props`: the Christmas
//! tree, its far twin and the star (see `assets/README.md`). Sydney and the Opera
//! House shell come from lightglts's `cityart`.

use glam::Vec3;
use lightrender::assets::{self, Assets, Installed};
use lightrender::figure::BadAsset;
use lightrender::{ModelId, ModelInfo};

/// One of each asset: the figures (the elves if they were baked here, else
/// the public-domain people), the animals, the props, and Sydney.
#[derive(Clone, Copy, Debug)]
pub struct Files<T> {
    pub figures: T,
    pub beasts: T,
    pub props: T,
    pub sydney: T,
}

/// Where the web client fetches each asset, relative to the page.
pub const URLS: Files<&str> = Files {
    figures: env!("LIGHTXMAS_URL_FIGURES"),
    beasts: env!("LIGHTXMAS_URL_BEASTS"),
    props: env!("LIGHTXMAS_URL_PROPS"),
    sydney: env!("LIGHTXMAS_URL_SYDNEY"),
};

/// The recorded carols, one for each stretch of a round.
#[derive(Clone, Copy, Debug)]
pub struct Music<T> {
    pub lobby: T,
    pub hiding: T,
    pub seeking: T,
    pub results: T,
}

/// Where the web client streams each recording, relative to the page:
/// Kevin MacLeod's carols (incompetech.com), CC BY 3.0, as
/// `assets/README.md` credits them.
pub const MUSIC: Music<&str> = Music {
    lobby: env!("LIGHTXMAS_URL_MUSIC_LOBBY"),
    hiding: env!("LIGHTXMAS_URL_MUSIC_HIDING"),
    seeking: env!("LIGHTXMAS_URL_MUSIC_SEEKING"),
    results: env!("LIGHTXMAS_URL_MUSIC_RESULTS"),
};

/// The web client's downloads, in `ready`'s order.
#[cfg(target_arch = "wasm32")]
const ORDER: [&str; 4] = [URLS.figures, URLS.beasts, URLS.props, URLS.sydney];

/// Starts the web client's downloads, as the page opens.
#[cfg(target_arch = "wasm32")]
pub fn fetch() {
    lightrender::web::start(&ORDER);
}

/// The fetched assets, installed: what a web `Gpu` waits on.
#[cfg(target_arch = "wasm32")]
pub async fn ready() -> Result<Installed, lightrender::web::LoadError> {
    lightrender::web::ready(ORDER, |[figures, beasts, props, sydney]| {
        install(Files {
            figures,
            beasts,
            props,
            sydney,
        })
    })
    .await
}

/// The surface slot (`Instance::with_surface`) of a building's wall:
/// storeys of window bays over a lit shopfront (`surfaces.wgsl`).
pub const FACADE: u8 = 0;
/// The slot of a building's wall dressed for Christmas: a `FACADE` with
/// bulbs under its roof, wreaths in some windows, and a garland over its
/// shops.
pub const FESTIVE: u8 = 1;
/// Low waterfront blocks, including their flat roofs.
pub const WATERFRONT: u8 = 2;

/// Parses the assets into lightrender, once.
pub fn install(files: Files<&[u8]>) -> Result<Installed, BadAsset> {
    let surfaces = [cityart::WATERFRONT, include_str!("surfaces.wgsl")].concat();
    assets::install(Assets {
        figures: files.figures,
        beasts: files.beasts,
        models: &[files.props, files.sydney],
        info: &Model::ALL.map(Model::info),
        surfaces: Some(&surfaces),
    })
}

#[cfg(not(target_arch = "wasm32"))]
pub const EMBEDDED: Files<&[u8]> = Files {
    figures: include_bytes!(env!("LIGHTXMAS_FIGURES")),
    beasts: include_bytes!("../assets/beasts.bin"),
    props: include_bytes!("../assets/props.bin"),
    sydney: cityart::SYDNEY,
};

/// The embedded assets, installed on the first call. Native code calls
/// this before it draws or asks after a model or a figure.
#[cfg(not(target_arch = "wasm32"))]
pub fn installed() -> Installed {
    install(EMBEDDED).expect("the embedded assets parse: `the_embedded_props_parse` checks them")
}

/// A scenery model: `assets/props.bin`'s in order, then `cityart`'s.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Model {
    /// The Christmas tree, 10 m tall, its boughs a cone from a fifth of the way up.
    Fir,
    /// The fir's twin for the distance and the wider shadow maps.
    FirFar,
    Star,
    /// The harbour foreshore, with cutouts for the water below.
    Sydney,
    /// A single curved, glazed Opera House roof.
    Shell,
}

impl Model {
    pub const ALL: [Model; 5] = [
        Model::Fir,
        Model::FirFar,
        Model::Star,
        Model::Sydney,
        Model::Shell,
    ];

    /// Its name in the file that holds it.
    pub const fn name(self) -> &'static str {
        match self {
            Model::Fir => "fir-0",
            Model::FirFar => "fir-0-far",
            Model::Star => "star",
            Model::Sydney => cityart::MODELS[0],
            Model::Shell => cityart::MODELS[1],
        }
    }

    fn info(self) -> ModelInfo {
        ModelInfo {
            far: match self {
                Model::Fir => Some(Model::FirFar.into()),
                Model::FirFar | Model::Star | Model::Sydney | Model::Shell => None,
            },
            ..ModelInfo::plain(self.name())
        }
    }

    /// How tall it stands, at scale 1, in metres.
    pub fn height(self) -> f32 {
        ModelId::from(self).height()
    }

    /// No point of it lies farther than this from its base, at scale 1.
    pub fn reach(self) -> f32 {
        ModelId::from(self).reach()
    }

    /// The box its leaves fill, at scale 1, or the whole model's if it has
    /// none: least corner, then greatest.
    pub fn crown(self) -> (Vec3, Vec3) {
        ModelId::from(self).crown()
    }
}

impl From<Model> for ModelId {
    fn from(m: Model) -> ModelId {
        ModelId(m as u16)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_embedded_props_parse() {
        installed();
        for m in Model::ALL {
            assert_eq!(ModelId::named(m.name()), Some(m.into()));
            assert!(ModelId::from(m).triangles() > 0);
            assert!(m.reach() >= m.height());
        }
        assert!(Model::Fir.height() > 9.0);
        assert_eq!(Model::Shell.height(), 1.0);
        assert!(Model::Sydney.height() >= 263.0);
        // Its needles start well above its foot, and its far twin stands
        // as tall.
        assert!(Model::Fir.crown().0.y > 1.8);
        assert!((Model::Fir.height() - Model::FirFar.height()).abs() < 0.5);
    }
}
