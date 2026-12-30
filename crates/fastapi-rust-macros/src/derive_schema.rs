//! `#[derive(Schema)]`: from the tokens of a struct, or of an enum without
//! data, to its `impl Schema`.
//!
//! The work is split in two plain functions over `proc_macro2` tokens, so
//! that both can be tested outside a compiler run: [`parse`] reads the type
//! into a [`Model`], or reports every reason it cannot be derived;
//! [`Model::to_impl`] writes the impl a user would write by hand with
//! `ObjectSchema` and `Definitions::define`. What is particular to enums is
//! in [`enums`].

use proc_macro2::TokenStream;
use quote::{ToTokens, quote, quote_spanned};
use syn::ext::IdentExt;
use syn::spanned::Spanned;
use syn::{Attribute, Data, DeriveInput, Fields, Ident, Type};

use self::enums::Variant;
use self::serde_attributes::{ContainerAttributes, FieldAttributes};

/// Expands `#[derive(Schema)]` on `input`: the impl, or one
/// `compile_error!` per problem, each pointing at its cause.
pub(crate) fn derive_schema(input: TokenStream) -> TokenStream {
    match parse(input) {
        Ok(model) => model.to_impl(),
        Err(error) => error.to_compile_error(),
    }
}

/// What the derive reads from a type.
pub(crate) struct Model {
    ident: Ident,
    /// The component name: the type's name, or its serde `rename`.
    name: String,
    shape: Shape,
    /// True when the type, a field or a variant is `#[deprecated]` or allows
    /// `deprecated`: the generated code then allows it too, as serde's does.
    allow_deprecated: bool,
}

/// What the values of the type are in JSON.
enum Shape {
    Object(Vec<Property>),
    Text(Vec<Variant>),
}

/// One field, as the JSON object has it.
pub(super) struct Property {
    /// The JSON key.
    pub(super) name: String,
    /// The field, as the struct names it.
    field: Ident,
    /// The field's type, without the parentheses or invisible groups around
    /// it.
    ty: Type,
    /// True when the field has a serde default, so serde always accepts an
    /// object without it. Otherwise the type decides, through
    /// `Schema::OPTIONAL`.
    pub(super) default: bool,
    /// The key of `skip_serializing_if`, on a field without a default: the
    /// type must then be optional, which the generated code asserts.
    skip_serializing_if: Option<syn::Path>,
}

/// Reads the type of `input`.
///
/// # Errors
///
/// Every reason the schema cannot be derived, combined into one error, in
/// source order: generic parameters, the shape of the type (a union, a tuple
/// or unit struct), the `serde` attributes of the type, then each field or
/// variant.
pub(crate) fn parse(input: TokenStream) -> syn::Result<Model> {
    let input: DeriveInput = syn::parse2(input)?;
    let mut errors = Vec::new();

    if !input.generics.params.is_empty() {
        errors.push(syn::Error::new_spanned(
            &input.generics,
            "`#[derive(Schema)]` does not support generic types: every instance would claim one component name; write the `impl Schema` by hand, with a name per instance",
        ));
    }

    let fields = match &input.data {
        Data::Struct(data) => match &data.fields {
            Fields::Named(fields) => Some(fields),
            Fields::Unnamed(fields) => {
                errors.push(not_a_named_struct(fields, "tuple structs"));
                None
            }
            Fields::Unit => {
                errors.push(not_a_named_struct(&input.ident, "unit structs"));
                None
            }
        },
        Data::Enum(_) => None,
        Data::Union(data) => {
            errors.push(not_a_named_struct(data.union_token, "unions"));
            None
        }
    };

    let mut allow_deprecated = mentions_deprecated(&input.attrs);
    let is_enum = matches!(input.data, Data::Enum(_));
    let container = ContainerAttributes::read(&input.attrs, is_enum, &mut errors);
    let variants = match &input.data {
        Data::Enum(data) => {
            let (variants, deprecated) = enums::read(&input.ident, data, &container, &mut errors);
            allow_deprecated |= deprecated;
            Some(variants)
        }
        _ => None,
    };

    let mut properties: Vec<Property> = Vec::new();
    for field in fields.iter().flat_map(|fields| &fields.named) {
        allow_deprecated |= mentions_deprecated(&field.attrs);
        let attributes = FieldAttributes::read(&field.attrs, &mut errors);
        let Some(ident) = &field.ident else { continue };
        if attributes.skip {
            continue;
        }
        let name = attributes.rename.unwrap_or_else(|| {
            let name = ident.unraw().to_string();
            container
                .rename_all
                .map_or_else(|| name.clone(), |rule| rule.apply(&name))
        });
        let default = attributes.default || container.default;
        if properties.iter().any(|property| property.name == name) {
            errors.push(syn::Error::new_spanned(
                ident,
                format!("two fields have the JSON name `{name}`"),
            ));
        }
        properties.push(Property {
            name,
            field: ident.clone(),
            ty: without_parentheses(&field.ty).clone(),
            default,
            skip_serializing_if: attributes.skip_serializing_if.filter(|_| !default),
        });
    }

    if let Some(error) = errors.into_iter().reduce(|mut first, error| {
        first.combine(error);
        first
    }) {
        return Err(error);
    }
    Ok(Model {
        name: container
            .rename
            .unwrap_or_else(|| input.ident.unraw().to_string()),
        ident: input.ident,
        shape: variants.map_or(Shape::Object(properties), Shape::Text),
        allow_deprecated,
    })
}

impl Model {
    /// The impls of the type.
    pub(crate) fn to_impl(&self) -> TokenStream {
        let allow = self.allow_deprecated.then(|| quote!(#[allow(deprecated)]));
        match &self.shape {
            Shape::Object(properties) => self.object(properties, allow.as_ref()),
            Shape::Text(variants) => {
                enums::to_impls(&self.ident, &self.name, variants, allow.as_ref())
            }
        }
    }

    /// The `impl Schema` of a struct: `schema()` refers to its name, and
    /// `definitions` defines that name as an object with one property per
    /// field, each asked for with `schema_of`, so that the named schemas of
    /// the fields are registered too.
    ///
    /// A field with a serde default is optional. Any other field is
    /// optional exactly when its type's `Schema::OPTIONAL` is true: serde
    /// reads a missing field through the type's `Deserialize`, so the type,
    /// not the macro, knows. After the impl, one `const` assertion per
    /// `skip_serializing_if` field without a default makes a required type
    /// there a compile error, at the attribute's key.
    ///
    /// `validate` calls `validate` on every field the JSON object has, at
    /// its JSON key, in declaration order: the constraints of the fields'
    /// types (and of the items of a `Vec`, the value of an `Option` or a
    /// `Box`) are checked where the schema publishes them. Skipped fields
    /// are not read from the request, so they are not checked.
    fn object(&self, fields: &[Property], allow: Option<&TokenStream>) -> TokenStream {
        let ident = &self.ident;
        let name = &self.name;
        let properties = fields.iter().map(|property| {
            let key = &property.name;
            let ty = &property.ty;
            if property.default {
                quote! {
                    let object = object.optional(#key, definitions.schema_of::<#ty>());
                }
            } else {
                quote! {
                    let object = if <#ty as ::fastapi_rust::Schema>::OPTIONAL {
                        object.optional(#key, definitions.schema_of::<#ty>())
                    } else {
                        object.required(#key, definitions.schema_of::<#ty>())
                    };
                }
            }
        });
        let checks = fields.iter().map(|property| {
            let key = &property.name;
            let field = &property.field;
            quote! {
                ::fastapi_rust::Schema::validate(&self.#field, at.key(#key), errors);
            }
        });
        let assertions = fields.iter().filter_map(|property| {
            let key = property.skip_serializing_if.as_ref()?;
            let ty = &property.ty;
            Some(quote_spanned! {key.span()=>
                #allow
                const _: () = ::core::assert!(
                    <#ty as ::fastapi_rust::Schema>::OPTIONAL,
                    "`#[serde(skip_serializing_if)]` needs a field serde may read missing: answers may leave the field out, so requests must be allowed to; make the field optional with `Option<..>` or `#[serde(default)]`",
                );
            })
        });
        quote! {
            #[automatically_derived]
            #allow
            impl ::fastapi_rust::Schema for #ident {
                fn schema() -> ::fastapi_rust::JsonSchema {
                    ::fastapi_rust::JsonSchema::reference(#name)
                }

                fn definitions(definitions: &mut ::fastapi_rust::Definitions) {
                    definitions.define::<Self>(#name, |definitions| {
                        let object = ::fastapi_rust::ObjectSchema::new();
                        #(#properties)*
                        ::fastapi_rust::JsonSchema::Object(object)
                    });
                }

                fn validate(
                    &self,
                    at: ::fastapi_rust::At<'_>,
                    errors: &mut ::std::vec::Vec<::fastapi_rust::ErrorDetail>,
                ) {
                    #(#checks)*
                    let _ = (at, errors);
                }
            }

            #(#assertions)*
        }
    }
}

/// `ty` without the parentheses and invisible groups around it: `((T))`,
/// or a type a `macro_rules!` passed in. They do not change the type, and
/// copied into the generated code they would only draw `unused_parens`.
fn without_parentheses(ty: &Type) -> &Type {
    let mut ty = ty;
    loop {
        match ty {
            Type::Group(group) => ty = &group.elem,
            Type::Paren(paren) => ty = &paren.elem,
            _ => return ty,
        }
    }
}

/// True when `attributes` hold `#[deprecated]` or `#[allow(deprecated)]`,
/// the test serde's derive applies before allowing `deprecated` in its
/// generated code.
fn mentions_deprecated(attributes: &[Attribute]) -> bool {
    attributes.iter().any(|attribute| {
        if attribute.path().is_ident("deprecated") {
            return true;
        }
        let mut allows = false;
        if attribute.path().is_ident("allow") {
            let _ = attribute.parse_nested_meta(|meta| {
                allows |= meta.path.is_ident("deprecated");
                Ok(())
            });
        }
        allows
    })
}

/// The error for a type that is not a struct with named fields, at `cause`.
fn not_a_named_struct(cause: impl ToTokens, what: &str) -> syn::Error {
    syn::Error::new_spanned(
        cause,
        format!(
            "`#[derive(Schema)]` supports structs with named fields and enums without data only, not {what}; write the `impl Schema` by hand"
        ),
    )
}

mod enums;
mod serde_attributes;

#[cfg(test)]
mod tests;
