//! The function under an attribute, `#[get]` and the others or
//! `#[dependency]`: what all of them ask of it.

use std::fmt;

use proc_macro2::{Ident, TokenStream};
use syn::{
    Attribute, FnArg, GenericArgument, Item, ItemFn, PathArguments, ReturnType, Type, TypeImplTrait,
};

use crate::route::Method;

/// What the attribute makes of the function. It is displayed as the subject
/// of the messages.
#[derive(Clone, Copy)]
pub(crate) enum Kind {
    Route(Method),
    Dependency,
}

impl fmt::Display for Kind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Route(_) => "a route handler",
            Self::Dependency => "a dependency",
        })
    }
}

impl Kind {
    /// The message for an item that is not a function.
    fn wrong_item(self) -> String {
        match self {
            Self::Route(method) => format!(
                "`#[{}]` goes on the `async fn` that handles the route",
                method.name()
            ),
            Self::Dependency => {
                "`#[dependency]` goes on the `async fn` that makes the value".to_owned()
            }
        }
    }

    fn why_not_generic(self) -> &'static str {
        match self {
            Self::Route(_) => "a route needs one concrete function",
            Self::Dependency => "`Depends` names one concrete function",
        }
    }

    /// What to do instead of making the function `name` generic.
    fn generic_hint(self, name: &Ident) -> String {
        let why = self.why_not_generic();
        match self {
            Self::Route(method) => format!(
                "{why}; register an instance by hand, as in `app.{}(path, {name}::<u32>)`",
                method.name()
            ),
            Self::Dependency => format!("{why}; write one function for each type"),
        }
    }
}

/// The attributes of `function` called `name`: those that go on what is
/// generated beside it too.
pub(crate) fn attributes<'a>(function: &'a ItemFn, name: &str) -> Vec<&'a Attribute> {
    let attributes = function.attrs.iter();
    attributes
        .filter(|attribute| attribute.path().is_ident(name))
        .collect()
}

/// Reads the function an attribute is on: a free `async fn` with no
/// generics.
///
/// # Errors
///
/// Every reason it cannot be a `kind`, combined into one error, in source
/// order.
pub(crate) fn parse_function(kind: Kind, item: TokenStream) -> syn::Result<ItemFn> {
    let function = match syn::parse2(item)? {
        Item::Fn(function) => function,
        other => {
            return Err(syn::Error::new_spanned(other, kind.wrong_item()));
        }
    };
    let signature = &function.sig;
    // With its `r#`, if any: the messages show code to write.
    let name = &signature.ident;
    let mut errors = Vec::new();
    if let Some(constness) = &signature.constness {
        errors.push(syn::Error::new_spanned(
            constness,
            format!("{kind} cannot be a `const fn`: remove `const`"),
        ));
    }
    if signature.asyncness.is_none() {
        errors.push(syn::Error::new_spanned(
            signature.fn_token,
            format!("{kind} must be an `async fn`: write `async fn {name}(..)`"),
        ));
    }
    if let Some(unsafety) = &signature.unsafety {
        errors.push(syn::Error::new_spanned(
            unsafety,
            format!("{kind} cannot be `unsafe`: the router calls it with no way to uphold its safety contract; remove `unsafe` and keep the `unsafe` block inside the body"),
        ));
    }
    if let Some(abi) = &signature.abi {
        errors.push(syn::Error::new_spanned(
            abi,
            format!("{kind} cannot have an ABI: remove `extern`"),
        ));
    }
    // A `where` clause alone leaves one concrete function: it is accepted.
    let generics = &signature.generics;
    if !generics.params.is_empty() {
        errors.push(syn::Error::new_spanned(
            generics,
            format!("{kind} cannot be generic: {}", kind.generic_hint(name)),
        ));
    }
    if let Some(FnArg::Receiver(receiver)) = signature.inputs.first() {
        errors.push(syn::Error::new_spanned(
            receiver,
            format!("{kind} is a free function, not a method: move it out of the `impl` block and take what it needs as arguments"),
        ));
    }
    for argument in &signature.inputs {
        if let FnArg::Typed(argument) = argument {
            if let Some(impl_trait) = impl_trait_in(&argument.ty) {
                // No instance can be named: `impl Trait` takes no turbofish.
                errors.push(syn::Error::new_spanned(
                    impl_trait,
                    format!("{kind} cannot be generic: {}; give this argument a concrete type instead of `impl Trait`", kind.why_not_generic()),
                ));
            }
        }
    }
    match errors.into_iter().reduce(|mut all, error| {
        all.combine(error);
        all
    }) {
        Some(error) => Err(error),
        None => Ok(function),
    }
}

/// The first `impl Trait` in `ty`, which makes a function generic when it
/// is the type of an argument.
pub(crate) fn impl_trait_in(ty: &Type) -> Option<&TypeImplTrait> {
    match ty {
        Type::ImplTrait(impl_trait) => Some(impl_trait),
        Type::Array(array) => impl_trait_in(&array.elem),
        Type::Group(group) => impl_trait_in(&group.elem),
        Type::Paren(paren) => impl_trait_in(&paren.elem),
        Type::Ptr(pointer) => impl_trait_in(&pointer.elem),
        Type::Reference(reference) => impl_trait_in(&reference.elem),
        Type::Slice(slice) => impl_trait_in(&slice.elem),
        Type::Tuple(tuple) => tuple.elems.iter().find_map(impl_trait_in),
        Type::Path(path) => path
            .qself
            .as_ref()
            .and_then(|qself| impl_trait_in(&qself.ty))
            .or_else(|| {
                path.path
                    .segments
                    .iter()
                    .find_map(|segment| impl_trait_in_arguments(&segment.arguments))
            }),
        _ => None,
    }
}

/// The first `impl Trait` in the generic arguments of a path segment.
fn impl_trait_in_arguments(arguments: &PathArguments) -> Option<&TypeImplTrait> {
    match arguments {
        PathArguments::AngleBracketed(arguments) => {
            arguments.args.iter().find_map(|argument| match argument {
                GenericArgument::Type(ty) => impl_trait_in(ty),
                GenericArgument::AssocType(assoc) => impl_trait_in(&assoc.ty),
                _ => None,
            })
        }
        PathArguments::Parenthesized(arguments) => arguments
            .inputs
            .iter()
            .find_map(impl_trait_in)
            .or_else(|| match &arguments.output {
                ReturnType::Type(_, ty) => impl_trait_in(ty),
                ReturnType::Default => None,
            }),
        PathArguments::None => None,
    }
}
