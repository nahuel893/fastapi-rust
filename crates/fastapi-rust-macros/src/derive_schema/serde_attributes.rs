//! The `#[serde(...)]` attributes the derive reads.
//!
//! The published schema must describe what serde reads and writes, so every
//! serde attribute is either read and applied, or rejected with an error at
//! its key. An attribute is let through without effect only when it cannot
//! change the JSON shape (`crate`, `expecting`). Anything else, including a
//! key this list does not know, is rejected: ignoring it could publish a
//! schema that differs from the behavior.

use syn::meta::ParseNestedMeta;
use syn::{Attribute, LitStr};

/// The serde attributes of the struct or enum itself.
#[derive(Default)]
pub(super) struct ContainerAttributes {
    /// `rename = "..."`: the component name.
    pub(super) rename: Option<String>,
    /// `rename_all = "..."`.
    pub(super) rename_all: Option<RenameRule>,
    /// `default` or `default = "..."`: every field may be missing.
    pub(super) default: bool,
}

/// The serde attributes of one field.
#[derive(Default)]
pub(super) struct FieldAttributes {
    /// `rename = "..."`: the JSON key.
    pub(super) rename: Option<String>,
    /// `default` or `default = "..."`: the field may be missing.
    pub(super) default: bool,
    /// `skip`: neither read nor written.
    pub(super) skip: bool,
    /// The key of `skip_serializing_if = "..."`, which is only accepted on a
    /// field that may be missing.
    pub(super) skip_serializing_if: Option<syn::Path>,
}

impl ContainerAttributes {
    /// Reads the serde attributes among `attributes`, pushing an error for
    /// each one that is rejected.
    pub(super) fn read(
        attributes: &[Attribute],
        is_enum: bool,
        errors: &mut Vec<syn::Error>,
    ) -> Self {
        let mut read = Self::default();
        for_each_key(attributes, errors, |meta, errors| {
            let key = key_of(meta);
            match key.as_str() {
                "rename" if one_name(meta) => read.rename = Some(string(meta)?.value()),
                "rename_all" if one_name(meta) => {
                    let rule = string(meta)?;
                    match RenameRule::from_name(&rule.value()) {
                        Some(rule) => read.rename_all = Some(rule),
                        None => errors.push(syn::Error::new(
                            rule.span(),
                            format!(
                                "unknown rename rule `{}`; expected one of {}",
                                rule.value(),
                                RenameRule::NAMES
                            ),
                        )),
                    }
                }
                "default" if !is_enum => {
                    skip_value(meta)?;
                    read.default = true;
                }
                "crate" | "expecting" => skip_value(meta)?,
                _ => {
                    let reason = match key.as_str() {
                        "rename" | "rename_all" => TWO_NAMES,
                        _ if is_enum => ENUM,
                        "deny_unknown_fields" => {
                            "serde then refuses keys the struct does not have, and the schema cannot say so"
                        }
                        "tag" | "content" | "untagged" => {
                            "it changes the JSON shape of the struct in a way the schema does not describe"
                        }
                        "transparent" => {
                            "the struct is read and written as its only field; write the `impl Schema` by hand, with that field's schema"
                        }
                        "from" | "try_from" | "into" => {
                            "the struct is read or written as another type; write the `impl Schema` by hand, with that type's schema"
                        }
                        _ => OPAQUE,
                    };
                    reject(meta, &key, reason, errors)?;
                }
            }
            Ok(())
        });
        read
    }
}

impl FieldAttributes {
    /// Reads the serde attributes among `attributes`, pushing an error for
    /// each one that is rejected.
    pub(super) fn read(attributes: &[Attribute], errors: &mut Vec<syn::Error>) -> Self {
        let mut read = Self::default();
        for_each_key(attributes, errors, |meta, errors| {
            let key = key_of(meta);
            match key.as_str() {
                "rename" if one_name(meta) => read.rename = Some(string(meta)?.value()),
                "default" => {
                    skip_value(meta)?;
                    read.default = true;
                }
                "skip" => read.skip = true,
                "skip_serializing_if" => {
                    string(meta)?;
                    read.skip_serializing_if = Some(meta.path.clone());
                }
                _ => {
                    let reason = match key.as_str() {
                        "flatten" => {
                            "the properties of the inner type would have to be merged into this object, which the schema API cannot do; write the `impl Schema` by hand"
                        }
                        "alias" => {
                            "serde also reads the field under the alias, which the schema cannot list"
                        }
                        "skip_serializing" | "skip_deserializing" => {
                            "the field is then read but not written, or written but not read, and one schema describes both; use `#[serde(skip)]` to leave it out of both"
                        }
                        "with" | "serialize_with" | "deserialize_with" => {
                            "the field is read or written by custom code whose JSON shape the derive cannot know; write the `impl Schema` by hand"
                        }
                        "rename" => TWO_NAMES,
                        _ => OPAQUE,
                    };
                    reject(meta, &key, reason, errors)?;
                }
            }
            Ok(())
        });
        read
    }
}

/// Reads the serde attributes of a variant: its `rename`, pushing an error
/// for any other.
pub(super) fn variant_rename(
    attributes: &[Attribute],
    errors: &mut Vec<syn::Error>,
) -> Option<String> {
    let mut rename = None;
    for_each_key(attributes, errors, |meta, errors| {
        let key = key_of(meta);
        match key.as_str() {
            "rename" if one_name(meta) => rename = Some(string(meta)?.value()),
            "rename" => reject(meta, &key, TWO_NAMES, errors)?,
            _ => reject(meta, &key, ENUM, errors)?,
        }
        Ok(())
    });
    rename
}

/// Why anything but a name is rejected on an enum or its variants.
const ENUM: &str =
    "the schema lists one text for each variant, and only `rename` and `rename_all` say which";

/// Why `rename(serialize = .., deserialize = ..)` is rejected.
const TWO_NAMES: &str =
    "a name for reading and another for writing cannot both be published; give one name";

/// Why a key the derive does not know is rejected.
const OPAQUE: &str = "the derive does not know how it changes the JSON shape";

/// The error for `#[serde(<key>)]`, rejected for `reason`, at the key.
pub(super) fn unsupported(path: &syn::Path, key: &str, reason: &str) -> syn::Error {
    syn::Error::new_spanned(
        path,
        format!("`#[derive(Schema)]` does not support `#[serde({key})]`: {reason}"),
    )
}

/// Pushes the error for a rejected key and moves past its value, so that the
/// keys after it are read too.
fn reject(
    meta: &ParseNestedMeta<'_>,
    key: &str,
    reason: &str,
    errors: &mut Vec<syn::Error>,
) -> syn::Result<()> {
    errors.push(unsupported(&meta.path, key, reason));
    skip_value(meta)
}

/// Calls `read` on every key of every `#[serde(...)]` among `attributes`. A
/// syntax error ends the attribute it is in, and is pushed.
fn for_each_key(
    attributes: &[Attribute],
    errors: &mut Vec<syn::Error>,
    mut read: impl FnMut(&ParseNestedMeta<'_>, &mut Vec<syn::Error>) -> syn::Result<()>,
) {
    for attribute in attributes
        .iter()
        .filter(|attribute| attribute.path().is_ident("serde"))
    {
        let mut found = Vec::new();
        let parsed = attribute.parse_nested_meta(|meta| read(&meta, &mut found));
        errors.append(&mut found);
        if let Err(error) = parsed {
            errors.push(error);
        }
    }
}

/// The key of `meta`, as written (`rename`, `skip_serializing_if`, ...).
fn key_of(meta: &ParseNestedMeta<'_>) -> String {
    let path = &meta.path;
    quote::quote!(#path).to_string().replace(' ', "")
}

/// True when the key is followed by `= "..."` rather than by
/// `(serialize = .., deserialize = ..)`.
fn one_name(meta: &ParseNestedMeta<'_>) -> bool {
    !meta.input.peek(syn::token::Paren)
}

/// The string after `=`.
fn string(meta: &ParseNestedMeta<'_>) -> syn::Result<LitStr> {
    meta.value()?.parse()
}

/// Moves past the value of a key: nothing, `= <expression>` or `(...)`.
fn skip_value(meta: &ParseNestedMeta<'_>) -> syn::Result<()> {
    if meta.input.peek(syn::Token![=]) {
        meta.value()?.parse::<syn::Expr>()?;
    } else if meta.input.peek(syn::token::Paren) {
        meta.parse_nested_meta(|inner| skip_value(&inner))?;
    }
    Ok(())
}

/// A rule of `rename_all`, applied to a name as serde applies it.
#[derive(Clone, Copy)]
pub(super) enum RenameRule {
    Lower,
    Upper,
    Pascal,
    Camel,
    Snake,
    ScreamingSnake,
    Kebab,
    ScreamingKebab,
}

impl RenameRule {
    /// The rules, by the name `rename_all` gives them.
    const ALL: [(&'static str, RenameRule); 8] = [
        ("lowercase", RenameRule::Lower),
        ("UPPERCASE", RenameRule::Upper),
        ("PascalCase", RenameRule::Pascal),
        ("camelCase", RenameRule::Camel),
        ("snake_case", RenameRule::Snake),
        ("SCREAMING_SNAKE_CASE", RenameRule::ScreamingSnake),
        ("kebab-case", RenameRule::Kebab),
        ("SCREAMING-KEBAB-CASE", RenameRule::ScreamingKebab),
    ];

    /// The names of the rules, for the error on an unknown one.
    const NAMES: &'static str = r#""lowercase", "UPPERCASE", "PascalCase", "camelCase", "snake_case", "SCREAMING_SNAKE_CASE", "kebab-case", "SCREAMING-KEBAB-CASE""#;

    fn from_name(name: &str) -> Option<Self> {
        Self::ALL
            .iter()
            .find(|(rule, _)| *rule == name)
            .map(|(_, rule)| *rule)
    }

    /// The text of the variant `variant` under this rule: serde's
    /// `RenameRule::apply_to_variant`, which expects a `PascalCase` name.
    pub(super) fn apply_to_variant(self, variant: &str) -> String {
        let snake = || {
            let mut snake = String::new();
            for (index, ch) in variant.char_indices() {
                if index > 0 && ch.is_uppercase() {
                    snake.push('_');
                }
                snake.push(ch.to_ascii_lowercase());
            }
            snake
        };
        match self {
            Self::Pascal => variant.to_owned(),
            Self::Lower => variant.to_ascii_lowercase(),
            Self::Upper => variant.to_ascii_uppercase(),
            Self::Camel => {
                let mut chars = variant.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_ascii_lowercase().to_string() + chars.as_str()
                })
            }
            Self::Snake => snake(),
            Self::ScreamingSnake => snake().to_ascii_uppercase(),
            Self::Kebab => snake().replace('_', "-"),
            Self::ScreamingKebab => snake().to_ascii_uppercase().replace('_', "-"),
        }
    }

    /// The JSON key of the field `field` under this rule: serde's
    /// `RenameRule::apply_to_field`, which expects a `snake_case` name.
    /// `lowercase` and `snake_case` leave a field name as it is.
    pub(super) fn apply(self, field: &str) -> String {
        match self {
            Self::Lower | Self::Snake => field.to_owned(),
            Self::Upper | Self::ScreamingSnake => field.to_ascii_uppercase(),
            Self::Pascal => {
                let mut pascal = String::new();
                let mut capitalize = true;
                for ch in field.chars() {
                    if ch == '_' {
                        capitalize = true;
                    } else if capitalize {
                        pascal.push(ch.to_ascii_uppercase());
                        capitalize = false;
                    } else {
                        pascal.push(ch);
                    }
                }
                pascal
            }
            Self::Camel => {
                let pascal = Self::Pascal.apply(field);
                let mut chars = pascal.chars();
                chars.next().map_or_else(String::new, |first| {
                    first.to_ascii_lowercase().to_string() + chars.as_str()
                })
            }
            Self::Kebab => field.replace('_', "-"),
            Self::ScreamingKebab => field.to_ascii_uppercase().replace('_', "-"),
        }
    }
}
