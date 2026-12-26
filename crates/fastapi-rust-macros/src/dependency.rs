//! `#[dependency]`: from an `async fn` to the function, unchanged, plus a type
//! named like it that implements `Dependency`.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::{ItemFn, ReturnType, Type};

use crate::function::{Kind, attributes, impl_trait_in, parse_function};

/// Expands `#[dependency]` with arguments `args` on `item`: the function and
/// its type, or one `compile_error!` per problem followed by the item
/// unchanged, so that the uses of the function do not fail too.
pub(crate) fn expand(args: &TokenStream, item: TokenStream) -> TokenStream {
    match parse(args, item.clone()) {
        Ok(dependency) => dependency.to_tokens(),
        Err(error) => {
            let mut tokens = error.to_compile_error();
            tokens.extend(item);
            tokens
        }
    }
}

pub(crate) struct Dependency {
    function: ItemFn,
    /// What the function returns.
    output: Type,
}

/// Reads the function from `item`.
///
/// # Errors
///
/// Every reason it cannot be a dependency, combined into one error, in
/// source order: an argument of the attribute, then what [`parse_function`]
/// refuses, then the return type.
pub(crate) fn parse(args: &TokenStream, item: TokenStream) -> syn::Result<Dependency> {
    let args = if args.is_empty() {
        Ok(())
    } else {
        Err(syn::Error::new_spanned(
            args,
            "`#[dependency]` takes no arguments: remove them",
        ))
    };
    let dependency = parse_function(Kind::Dependency, item).and_then(|function| {
        let output = parse_output(&function)?;
        Ok(Dependency { function, output })
    });
    match (args, dependency) {
        (Ok(()), dependency) => dependency,
        (Err(error), Ok(_)) => Err(error),
        (Err(mut args), Err(error)) => {
            args.combine(error);
            Err(args)
        }
    }
}

/// Reads the return type, which becomes the type of the value: it must have
/// a name. That it is a `Result` is left to the compiler, which sees through
/// aliases.
fn parse_output(function: &ItemFn) -> syn::Result<Type> {
    let ReturnType::Type(_, output) = &function.sig.output else {
        return Err(syn::Error::new_spanned(
            &function.sig,
            "a dependency must return a `Result` with its value, as in `-> Result<Db, HttpError>`",
        ));
    };
    match impl_trait_in(output) {
        Some(impl_trait) => Err(syn::Error::new_spanned(
            impl_trait,
            "a dependency must name the type of its value: write a concrete type instead of `impl Trait`",
        )),
        None => Ok((**output).clone()),
    }
}

impl Dependency {
    /// Writes the function back, unchanged, followed by a type named like it
    /// and the `impl Dependency` that calls it. As for a route, the type is
    /// an empty braced struct, so that it does not clash with the function,
    /// and has its visibility, `cfg` and `deprecated` attributes.
    fn to_tokens(&self) -> TokenStream {
        let Self { function, output } = self;
        let ident = &function.sig.ident;
        let vis = &function.vis;
        let cfgs = attributes(function, "cfg");
        let deprecated = attributes(function, "deprecated");
        let allow_deprecated = (!deprecated.is_empty()).then(|| quote! { #[allow(deprecated)] });
        let doc = format!(
            "The dependency `{ident}`: ask for its value with `Depends<{ident}>`, or replace it with `FastApi::override_dependency::<{ident}, _>`."
        );
        // Hygienic, so that they cannot capture a function of the same name.
        let route = Ident::new("route", Span::mixed_site());
        let operation = Ident::new("operation", Span::mixed_site());
        let parts = Ident::new("parts", Span::mixed_site());
        let mut tokens = function.to_token_stream();
        tokens.extend(quote! {
            #(#cfgs)*
            #(#deprecated)*
            #[doc = #doc]
            #[allow(non_camel_case_types)]
            #vis struct #ident {}

            #(#cfgs)*
            #allow_deprecated
            impl ::fastapi_rust::Dependency for #ident {
                type Value = <#output as ::fastapi_rust::DependencyResult>::Value;

                fn describe(
                    #route: &::fastapi_rust::RouteInfo<'_>,
                    #operation: &mut ::fastapi_rust::Operation,
                ) -> ::core::result::Result<(), ::fastapi_rust::OperationError> {
                    ::fastapi_rust::DependencyFn::describe(&#ident, #route, #operation)
                }

                async fn resolve(
                    #parts: &mut ::fastapi_rust::__private::Parts,
                ) -> ::core::result::Result<Self::Value, ::fastapi_rust::__private::Response> {
                    ::fastapi_rust::DependencyFn::call(#ident, #parts).await
                }
            }
        });
        tokens
    }
}

#[cfg(test)]
mod tests;
