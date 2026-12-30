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
use syn::ext::IdentExt;
use syn::parse::{ParseStream, Parser};
use syn::{ItemFn, LitStr};

use crate::function::{Kind, attributes, parse_function};
use crate::options::{Options, documentation};
use crate::path_template::PathTemplate;

/// The HTTP method of a route attribute, which is also the name of the
/// attribute.
#[derive(Clone, Copy)]
pub(crate) enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

impl Method {
    /// The name of the attribute.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Post => "post",
            Self::Put => "put",
            Self::Patch => "patch",
            Self::Delete => "delete",
        }
    }

    /// The variant of `fastapi_rust::Method`.
    fn variant(self) -> &'static str {
        match self {
            Self::Get => "Get",
            Self::Post => "Post",
            Self::Put => "Put",
            Self::Patch => "Patch",
            Self::Delete => "Delete",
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

/// What a route attribute reads: the method, the path, the options and the
/// handler.
pub(crate) struct Route {
    method: Method,
    path: LitStr,
    options: Options,
    function: ItemFn,
}

/// Reads the path and the options from `args` and the handler from `item`.
///
/// # Errors
///
/// Every reason the route cannot be declared, combined into one error, in
/// source order: the path (missing, not a string literal, or not a valid path
/// template), the options, then the function's qualifiers, generics and
/// receiver.
pub(crate) fn parse(method: Method, args: TokenStream, item: TokenStream) -> syn::Result<Route> {
    let arguments = (|input: ParseStream<'_>| parse_arguments(method, input)).parse2(args);
    let function = parse_function(Kind::Route(method), item);
    match (arguments, function) {
        (Ok((path, options)), Ok(function)) => Ok(Route {
            method,
            path,
            options,
            function,
        }),
        (Err(mut arguments), Err(function)) => {
            arguments.combine(function);
            Err(arguments)
        }
        (Err(error), Ok(_)) | (Ok(_), Err(error)) => Err(error),
    }
}

/// Reads the path and then the options.
fn parse_arguments(method: Method, input: ParseStream<'_>) -> syn::Result<(LitStr, Options)> {
    let path = read_path(method, input)?;
    match (check_path(&path), Options::parse(input)) {
        (Ok(()), Ok(options)) => Ok((path, options)),
        (Err(mut path), Err(options)) => {
            path.combine(options);
            Err(path)
        }
        (Err(error), Ok(_)) | (Ok(()), Err(error)) => Err(error),
    }
}

/// Reads the path: a string literal.
fn read_path(method: Method, input: ParseStream<'_>) -> syn::Result<LitStr> {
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
    input.parse()
}

/// Whether `path` is a valid path template, or the empty path of a route that
/// is the prefix of its router.
fn check_path(path: &LitStr) -> syn::Result<()> {
    if !path.suffix().is_empty() {
        return Err(syn::Error::new(
            path.span(),
            "the route path cannot have a suffix: write it as a plain string literal",
        ));
    }
    // The grammar the app checks when the route is registered, from the same
    // source file, so the two cannot disagree.
    if path.value().is_empty() {
        return Ok(());
    }
    if let Err(error) = PathTemplate::parse(&path.value()) {
        return Err(syn::Error::new(
            path.span(),
            format!("invalid route path: {error}"),
        ));
    }
    Ok(())
}

impl Route {
    /// Writes the function back, unchanged, followed by a type named like it
    /// and the `impl Route` that registers it with its options.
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
            options,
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
        let method = Ident::new(method.variant(), Span::call_site());
        let options =
            options.to_tokens(&ident.unraw().to_string(), &documentation(&function.attrs));
        // Hygienic, so that it cannot capture a handler named `router`.
        let router = Ident::new("router", Span::mixed_site());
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
                fn register(#router: ::fastapi_rust::ApiRouter) -> ::fastapi_rust::ApiRouter {
                    ::fastapi_rust::ApiRouter::route(
                        #router,
                        ::fastapi_rust::Method::#method,
                        #path,
                        #options,
                        #ident,
                    )
                }
            }
        });
        tokens
    }
}

#[cfg(test)]
mod tests;
