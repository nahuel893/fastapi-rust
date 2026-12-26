//! `#[get("/...")]` and the other route attributes: from a handler's tokens
//! to the handler, unchanged, plus the `Route` that registers it.
//!
//! As for the derive, the work is split in plain functions over
//! `proc_macro2` tokens, so that it can be tested outside a compiler run:
//! [`parse`] checks the attribute's argument and the function, reporting
//! every problem at once; [`Route::to_tokens`] writes the function back and
//! the `impl Route` a user would write by hand.

use proc_macro2::{Ident, Span, TokenStream};
use quote::{ToTokens, quote};
use syn::parse::{ParseStream, Parser};
use syn::{ItemFn, LitStr};

use crate::function::{Kind, attributes, parse_function};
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
    pub(crate) fn name(self) -> &'static str {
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
    let function = parse_function(Kind::Route(method), item);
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
        let cfgs = attributes(function, "cfg");
        // The route of a deprecated handler is deprecated too, so that
        // `add_route::<old>()` warns as `app.get(path, old)` does.
        let deprecated = attributes(function, "deprecated");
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
