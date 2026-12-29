//! The built-in anti-cheat list, `core/data/anti-cheat.toml`, built into the binary: for each
//! product, the file and folder names in a game's folder and the service and driver names that
//! show it. Editing the file changes the list with no code change.

use serde::Deserialize;

use crate::{Error, Result};

const BUILTIN: &str = include_str!("../data/anti-cheat.toml");
const SCHEMA: u32 = 1;

/// One anti-cheat product.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Product {
    /// The name shown for `{antiCheat}`, such as `Easy Anti-Cheat`.
    pub name: String,
    /// File and folder names in a game's folder, lowercase, matched whole in any case.
    #[serde(default)]
    pub files: Vec<String>,
    /// Service and kernel driver names, lowercase, matched as prefixes in any case.
    #[serde(default)]
    pub services: Vec<String>,
    /// Where the entry comes from.
    pub source: String,
    /// Games it was found in, and where.
    #[serde(default)]
    pub seen: Vec<String>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ListFile {
    schema: u32,
    #[serde(rename = "product")]
    products: Vec<Product>,
}

/// The anti-cheat products CodeHUD knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AntiCheatList {
    products: Vec<Product>,
}

impl AntiCheatList {
    /// The list built into this binary.
    ///
    /// # Errors
    /// Returns [`Error::AntiCheatList`] if the built-in file is not valid, which its test rules
    /// out.
    pub fn builtin() -> Result<Self> {
        Self::parse(BUILTIN)
    }

    /// A list from TOML text in the built-in file's format.
    ///
    /// # Errors
    /// Returns [`Error::AntiCheatList`] when the text is not valid TOML in that format, has
    /// another schema, or lists a product without a name, a source or any name to match, a
    /// name that is not lowercase, a product twice or a file name under two products.
    pub fn parse(text: &str) -> Result<Self> {
        let file: ListFile = toml::from_str(text).map_err(|error| invalid(error.to_string()))?;
        if file.schema != SCHEMA {
            return Err(invalid(format!("schema {} is not {SCHEMA}", file.schema)));
        }
        check(&file.products)?;
        Ok(Self {
            products: file.products,
        })
    }

    /// Every product.
    pub fn products(&self) -> &[Product] {
        &self.products
    }

    /// The product that a file or folder name in a game's folder shows.
    pub fn product_for_file(&self, name: &str) -> Option<&Product> {
        let name = name.to_ascii_lowercase();
        self.products
            .iter()
            .find(|product| product.files.contains(&name))
    }

    /// The product that a service or kernel driver name shows.
    pub fn product_for_service(&self, name: &str) -> Option<&Product> {
        let name = name.to_ascii_lowercase();
        self.products.iter().find(|product| {
            product
                .services
                .iter()
                .any(|prefix| name.starts_with(prefix.as_str()))
        })
    }
}

fn invalid(reason: impl Into<String>) -> Error {
    Error::AntiCheatList {
        reason: reason.into(),
    }
}

fn check(products: &[Product]) -> Result<()> {
    for (index, product) in products.iter().enumerate() {
        let name = product.name.trim();
        if name.is_empty() {
            return Err(invalid(format!("product {} has no name", index + 1)));
        }
        if product.source.trim().is_empty() {
            return Err(invalid(format!("{name} has no source")));
        }
        if product.files.is_empty() && product.services.is_empty() {
            return Err(invalid(format!("{name} has no file or service names")));
        }
        if let Some(marker) = product
            .files
            .iter()
            .chain(&product.services)
            .find(|marker| marker.is_empty() || **marker != marker.to_ascii_lowercase())
        {
            return Err(invalid(format!(
                "{name} has `{marker}`, which is not a lowercase name"
            )));
        }
        let earlier = &products[..index];
        if earlier.iter().any(|other| other.name == product.name) {
            return Err(invalid(format!("{name} is listed twice")));
        }
        if let Some(file) = product
            .files
            .iter()
            .find(|file| earlier.iter().any(|other| other.files.contains(file)))
        {
            return Err(invalid(format!("`{file}` is listed under two products")));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin() -> AntiCheatList {
        AntiCheatList::builtin().unwrap_or_else(|error| panic!("{error}"))
    }

    fn file_product(name: &str) -> Option<String> {
        builtin()
            .product_for_file(name)
            .map(|product| product.name.clone())
    }

    fn service_product(name: &str) -> Option<String> {
        builtin()
            .product_for_service(name)
            .map(|product| product.name.clone())
    }

    #[test]
    fn test_builtin_list_has_m0_9_products_with_sources() {
        let list = builtin();
        let names: Vec<&str> = list
            .products()
            .iter()
            .map(|product| product.name.as_str())
            .collect();

        assert_eq!(
            names,
            [
                "Easy Anti-Cheat",
                "BattlEye",
                "EA AntiCheat",
                "nProtect GameGuard",
                "XIGNCODE3",
                "mhyprot",
                "PunkBuster",
                "FACEIT",
                "Riot Vanguard",
                "ESEA",
            ]
        );
        assert!(
            list.products()
                .iter()
                .all(|product| product.source.contains("M0.9"))
        );
    }

    #[test]
    fn test_builtin_list_matches_file_names_in_any_case() {
        assert_eq!(
            file_product("EasyAntiCheat").as_deref(),
            Some("Easy Anti-Cheat")
        );
        assert_eq!(
            file_product("beclient_x64.dll").as_deref(),
            Some("BattlEye")
        );
        assert_eq!(file_product("binaries"), None);
        assert_eq!(file_product("easyanticheat_eos_extra"), None);
    }

    #[test]
    fn test_builtin_list_matches_service_prefixes_in_any_case() {
        assert_eq!(service_product("BEDaisy").as_deref(), Some("BattlEye"));
        assert_eq!(service_product("vgk").as_deref(), Some("Riot Vanguard"));
        assert_eq!(
            service_product("EasyAntiCheat_EOS").as_deref(),
            Some("Easy Anti-Cheat")
        );
        assert_eq!(service_product("Dhcp"), None);
    }

    #[test]
    fn test_parse_refuses_broken_lists() {
        let product = |name: &str, files: &str| {
            format!("[[product]]\nname = \"{name}\"\nfiles = [{files}]\nsource = \"test\"\n")
        };
        for text in [
            format!("schema = 2\n{}", product("One", "\"one\"")),
            format!("schema = 1\n{}", product("", "\"one\"")),
            format!("schema = 1\n{}", product("One", "")),
            format!("schema = 1\n{}", product("One", "\"One.exe\"")),
            format!(
                "schema = 1\n{}{}",
                product("One", "\"one\""),
                product("One", "\"two\"")
            ),
            format!(
                "schema = 1\n{}{}",
                product("One", "\"one\""),
                product("Two", "\"one\"")
            ),
            "schema = 1\n[[product]]\nname = \"One\"\nfiles = [\"one\"]\n".to_owned(),
            format!("schema = 1\nextra = true\n{}", product("One", "\"one\"")),
        ] {
            assert!(
                matches!(
                    AntiCheatList::parse(&text),
                    Err(Error::AntiCheatList { .. })
                ),
                "{text}"
            );
        }
    }
}
