//! `#[get("/...")]` and the other route attributes: from a handler's tokens
//! to the handler, unchanged, plus the `Route` that registers it.
//!
//! As for the derive, the work is split in plain functions over
//! `proc_macro2` tokens, so that it can be tested outside a compiler run:
//! [`parse`] checks the attribute's argument and the function, reporting
//! every problem at once; [`Route::to_tokens`] writes the function back and
//! the `impl Route` a user would write by hand.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote};
use syn::parse::{ParseStream, Parser};
use syn::{
    FnArg, GenericArgument, Ident, Item, ItemFn, LitStr, PathArguments, ReturnType, Type,
    TypeImplTrait,
};

use crate::path_template::PathTemplate;

/// The HTTP method of a route attribute, which is also the name of the
/// attribute and of the `FastApi` method it calls.
#[derive(Clone, Copy)]
pub(crate) enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    /// The name of the attribute and of the `FastApi` method.
    fn name(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
            Self::Put => "put",
            Self::Patch => "patch",
            Self::Delete => "delete",
        }
    }

    /// The method as HTTP writes it.
    fn http(self) -> &'static str {
        match self {
            Self::Get => "GET",
            Self::Post => "POST",
            Self::Put => "PUT",
            Self::Patch => "PATCH",
            Self::Delete => "DELETE",
        }
    }
}

/// Expands a route attribute with arguments `args` on `item`: the function
/// and its route, or one `compile_error!` per problem followed by the item
/// unchanged, so that the uses of the function do not fail too.
pub(crate) fn expand(method: Method, args: TokenStream, item: TokenStream) -> TokenStream {
    match parse(method, args, item.clone()) {
        Ok(route) => route.to_tokens(),
        Err(error) => {
            let mut tokens = error.to_compile_error();
            tokens.extend(item);
            tokens
        }
    }
}

/// What a route attribute reads: the method, the path and the handler.
pub(crate) struct Route {
    method: Method,
    path: LitStr,
    function: ItemFn,
}

/// Reads the path from `args` and the handler from `item`.
///
/// # Errors
///
/// Every reason the route cannot be declared, combined into one error, in
/// source order: the argument (missing, not one string literal, or not a
/// valid path template), then the function's qualifiers, generics and
/// receiver.
pub(crate) fn parse(method: Method, args: TokenStream, item: TokenStream) -> syn::Result<Route> {
    let path = (|input: ParseStream<'_>| parse_path(method, input)).parse2(args);
    let function = parse_function(method, item);
    match (path, function) {
        (Ok(path), Ok(function)) => Ok(Route {
            method,
            path,
            function,
        }),
        (Err(mut path), Err(function)) => {
            path.combine(function);
            Err(path)
        }
        (Err(error), Ok(_)) | (Ok(_), Err(error)) => Err(error),
    }
}

/// Reads the argument: one string literal holding a valid path template.
fn parse_path(method: Method, input: ParseStream<'_>) -> syn::Result<LitStr> {
    let name = method.name();
    if input.is_empty() {
        // At the attribute: `input.error` would add "unexpected end of input".
        return Err(syn::Error::new(
            Span::call_site(),
            format!("`#[{name}]` needs the route path, as in `#[{name}(\"/items/{{id}}\")]`"),
        ));
    }
    if !input.peek(LitStr) {
        return Err(input.error(format!(
            "the route path must be a string literal, as in `#[{name}(\"/items/{{id}}\")]`"
        )));
    }
    let path: LitStr = input.parse()?;
    if !input.is_empty() {
        return Err(input.error(format!(
            "`#[{name}]` takes the route path only: remove what follows it"
        )));
    }
    if !path.suffix().is_empty() {
        return Err(syn::Error::new(
            path.span(),
            "the route path cannot have a suffix: write it as a plain string literal",
        ));
    }
    // The grammar the app checks when the route is registered, from the same
    // source file, so the two cannot disagree.
    if let Err(error) = PathTemplate::parse(&path.value()) {
        return Err(syn::Error::new(
            path.span(),
            format!("invalid route path: {error}"),
        ));
    }
    Ok(path)
}

/// Reads the handler: a free `async fn` with no generics.
fn parse_function(method: Method, item: TokenStream) -> syn::Result<ItemFn> {
    let function = match syn::parse2(item)? {
        Item::Fn(function) => function,
        other => {
            return Err(syn::Error::new_spanned(
                other,
                format!(
                    "`#[{}]` goes on the `async fn` that handles the route",
                    method.name()
                ),
            ));
        }
    };
    let signature = &function.sig;
    // With its `r#`, if any: the messages show code to write.
    let name = &signature.ident;
    let mut errors = Vec::new();
    if let Some(constness) = &signature.constness {
        errors.push(syn::Error::new_spanned(
            constness,
            "a route handler cannot be a `const fn`: remove `const`",
        ));
    }
    if signature.asyncness.is_none() {
        errors.push(syn::Error::new_spanned(
            signature.fn_token,
            format!("a route handler must be an `async fn`: write `async fn {name}(..)`"),
        ));
    }
    if let Some(unsafety) = &signature.unsafety {
        errors.push(syn::Error::new_spanned(
            unsafety,
            "a route handler cannot be `unsafe`: the router calls it with no way to uphold its safety contract; remove `unsafe` and keep the `unsafe` block inside the body",
        ));
    }
    if let Some(abi) = &signature.abi {
        errors.push(syn::Error::new_spanned(
            abi,
            "a route handler cannot have an ABI: remove `extern`",
        ));
    }
    // A `where` clause alone leaves one concrete function: it is accepted.
    let generics = &signature.generics;
    if !generics.params.is_empty() {
        errors.push(syn::Error::new_spanned(
            generics,
            format!(
                "a route handler cannot be generic: a route needs one concrete function; register an instance by hand, as in `app.{}(path, {name}::<u32>)`",
                method.name()
            ),
        ));
    }
    if let Some(FnArg::Receiver(receiver)) = signature.inputs.first() {
        errors.push(syn::Error::new_spanned(
            receiver,
            "a route handler is a free function, not a method: move it out of the `impl` block and take what it needs as arguments",
        ));
    }
    for argument in &signature.inputs {
        if let FnArg::Typed(argument) = argument {
            if let Some(impl_trait) = impl_trait_in(&argument.ty) {
                // No instance can be named: `impl Trait` takes no turbofish.
                errors.push(syn::Error::new_spanned(
                    impl_trait,
                    "a route handler cannot be generic: a route needs one concrete function; give this argument a concrete type instead of `impl Trait`",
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
fn impl_trait_in(ty: &Type) -> Option<&TypeImplTrait> {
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

impl Route {
    /// Writes the function back, unchanged, followed by a type named like it
    /// and the `impl Route` that registers it with the `FastApi` method of
    /// the attribute.
    ///
    /// The type is an empty braced struct: it lives in the type namespace
    /// only, so it does not clash with the function, which lives in the value
    /// namespace. It takes the function's visibility and `cfg` attributes, so
    /// the route exists wherever the function does, and its `deprecated`
    /// attribute, so that registering the route warns as registering the
    /// function does.
    pub(crate) fn to_tokens(&self) -> TokenStream {
        let Self {
            method,
            path,
            function,
        } = self;
        let ident = &function.sig.ident;
        let vis = &function.vis;
        let cfgs: Vec<_> = function
            .attrs
            .iter()
            .filter(|attribute| attribute.path().is_ident("cfg"))
            .collect();
        // The route of a deprecated handler is deprecated too, so that
        // `add_route::<old>()` warns as `app.get(path, old)` does.
        let deprecated: Vec<_> = function
            .attrs
            .iter()
            .filter(|attribute| attribute.path().is_ident("deprecated"))
            .collect();
        let allow_deprecated = (!deprecated.is_empty()).then(|| quote! { #[allow(deprecated)] });
        // With its `r#`, if any, so that the snippet compiles.
        let doc = format!(
            "The route `{} {}`, handled by `{ident}`: register it with `FastApi::add_route::<{ident}>()`.",
            method.http(),
            path.value(),
        );
        let engine_method = Ident::new(method.name(), Span::call_site());
        // Hygienic, so that it cannot capture a handler named `app`.
        let app = Ident::new("app", Span::mixed_site());
        let mut tokens = function.to_token_stream();
        tokens.extend(quote! {
            #(#cfgs)*
            #(#deprecated)*
            #[doc = #doc]
            #[allow(non_camel_case_types)]
            #vis struct #ident {}

            #(#cfgs)*
            #allow_deprecated
            impl ::fastapi_rust::Route for #ident {
                fn register(#app: ::fastapi_rust::FastApi) -> ::fastapi_rust::FastApi {
                    ::fastapi_rust::FastApi::#engine_method(#app, #path, #ident)
                }
            }
        });
        tokens
    }
}

#[cfg(test)]
mod tests;
