//! The options of a route attribute, `#[get("/items", tags = ["items"])]`,
//! and the description a doc comment gives to its route.

use proc_macro2::TokenStream;
use quote::quote;
use syn::parse::ParseStream;
use syn::{Attribute, Expr, ExprLit, Ident, Lit, LitBool, LitStr, Meta, Path, Token};

/// The options, as the message for an unknown one lists them.
const NAMES: &str = "`tags`, `summary`, `description`, `operation_id`, `deprecated`, `include_in_schema` and `dependencies`";

/// What a route attribute says after the path.
#[derive(Default)]
pub(crate) struct Options {
    tags: Vec<LitStr>,
    summary: Option<LitStr>,
    description: Option<LitStr>,
    operation_id: Option<LitStr>,
    deprecated: Option<LitBool>,
    include_in_schema: Option<LitBool>,
    dependencies: Vec<Path>,
}

impl Options {
    /// Reads `, name = value` until the end of `input`.
    ///
    /// # Errors
    ///
    /// Every problem, combined into one error, in source order. What does
    /// not read as `name = value` ends the reading.
    pub(crate) fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let mut options = Self::default();
        let mut seen: Vec<Ident> = Vec::new();
        let mut errors: Option<syn::Error> = None;
        while !input.is_empty() {
            let read = options.parse_one(input, &mut seen);
            let (error, ends) = match read {
                Ok(None) => continue,
                Ok(Some(error)) => (error, false),
                Err(error) => (error, true),
            };
            match &mut errors {
                Some(errors) => errors.combine(error),
                None => errors = Some(error),
            }
            if ends {
                break;
            }
        }
        // What was not read would be an error of its own.
        if errors.is_some() {
            input.parse::<TokenStream>()?;
        }
        errors.map_or(Ok(options), Err)
    }

    /// Reads one option. The `Err` is a syntax error, and the inner one a
    /// problem of an option that was read whole.
    fn parse_one(
        &mut self,
        input: ParseStream<'_>,
        seen: &mut Vec<Ident>,
    ) -> syn::Result<Option<syn::Error>> {
        if !input.peek(Token![,]) {
            return Err(input.error("expected `,` and an option, as in `, tags = [\"items\"]`"));
        }
        input.parse::<Token![,]>()?;
        if input.is_empty() {
            return Ok(None);
        }
        if !input.peek(Ident) {
            return Err(input.error(format!(
                "expected an option, as in `tags = [\"items\"]`: the options are {NAMES}"
            )));
        }
        let name: Ident = input.parse()?;
        if !input.peek(Token![=]) {
            return Err(syn::Error::new(
                name.span(),
                format!("expected a value: `{name} = ...`"),
            ));
        }
        input.parse::<Token![=]>()?;
        let value: Expr = input.parse()?;
        let repeated = seen.contains(&name);
        let read = self.set(&name, value);
        seen.push(name.clone());
        Ok(match read {
            Ok(()) if repeated => Some(syn::Error::new(
                name.span(),
                format!("`{name}` is given twice"),
            )),
            Ok(()) => None,
            Err(error) => Some(error),
        })
    }

    fn set(&mut self, name: &Ident, value: Expr) -> syn::Result<()> {
        match name.to_string().as_str() {
            "tags" => {
                let message = "`tags` is a list of string literals: `tags = [\"items\"]`";
                let tags = list(value, message)?.into_iter();
                self.tags = tags
                    .map(|tag| string(tag, message))
                    .collect::<syn::Result<_>>()?;
            }
            "summary" => self.summary = Some(text(name, value)?),
            "description" => self.description = Some(text(name, value)?),
            "operation_id" => self.operation_id = Some(text(name, value)?),
            "deprecated" => self.deprecated = Some(boolean(name, value)?),
            "include_in_schema" => self.include_in_schema = Some(boolean(name, value)?),
            "dependencies" => {
                let message = "`dependencies` is a list of `#[dependency]` functions: `dependencies = [current_user]`";
                let dependencies = list(value, message)?.into_iter();
                self.dependencies = dependencies
                    .map(|dependency| match ungrouped(dependency) {
                        Expr::Path(path) if path.qself.is_none() && path.attrs.is_empty() => {
                            Ok(path.path)
                        }
                        other => Err(syn::Error::new_spanned(other, message)),
                    })
                    .collect::<syn::Result<_>>()?;
            }
            "status_code" | "response_model" => {
                return Err(syn::Error::new(
                    name.span(),
                    format!(
                        "`{name}` is not an option: the return type of the function says it, as in `-> Created<Json<Item>>`"
                    ),
                ));
            }
            _ => {
                return Err(syn::Error::new(
                    name.span(),
                    format!("unknown option `{name}`: the options are {NAMES}"),
                ));
            }
        }
        Ok(())
    }

    /// The `RouteOptions` of the function `name` with the doc comments
    /// `documentation`.
    pub(crate) fn to_tokens(&self, name: &str, documentation: &str) -> TokenStream {
        let Self {
            tags,
            summary,
            description,
            operation_id,
            deprecated,
            include_in_schema,
            dependencies,
        } = self;
        let summary = summary.iter();
        // An empty one is none, as in FastAPI.
        let description = match description {
            Some(description) if !description.value().is_empty() => {
                Some(quote! { .description(#description) })
            }
            _ if documentation.is_empty() => None,
            _ => Some(quote! { .description(#documentation) }),
        };
        let operation_id = operation_id.iter();
        let deprecated = deprecated.iter();
        let include_in_schema = include_in_schema.iter();
        quote! {
            ::fastapi_rust::RouteOptions::named(#name)
                #(.tag(#tags))*
                #(.summary(#summary))*
                #description
                #(.operation_id(#operation_id))*
                #(.deprecated(#deprecated))*
                #(.include_in_schema(#include_in_schema))*
                #(.depends::<#dependencies>())*
        }
    }
}

/// `value` without the invisible delimiters a `macro_rules!` puts around a
/// fragment such as `$tag:literal`.
fn ungrouped(mut value: Expr) -> Expr {
    while let Expr::Group(group) = value {
        value = *group.expr;
    }
    value
}

fn list(value: Expr, message: &str) -> syn::Result<Vec<Expr>> {
    match ungrouped(value) {
        Expr::Array(array) => Ok(array.elems.into_iter().collect()),
        other => Err(syn::Error::new_spanned(other, message)),
    }
}

fn string(value: Expr, message: &str) -> syn::Result<LitStr> {
    match ungrouped(value) {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => Ok(text),
        other => Err(syn::Error::new_spanned(other, message)),
    }
}

fn text(name: &Ident, value: Expr) -> syn::Result<LitStr> {
    string(
        value,
        &format!("`{name}` is a string literal: `{name} = \"...\"`"),
    )
}

fn boolean(name: &Ident, value: Expr) -> syn::Result<LitBool> {
    match ungrouped(value) {
        Expr::Lit(ExprLit {
            lit: Lit::Bool(value),
            ..
        }) => Ok(value),
        other => Err(syn::Error::new_spanned(
            other,
            format!("`{name}` is `true` or `false`"),
        )),
    }
}

/// The text of the doc comments among `attributes`, without the indentation
/// all its lines have or the blank lines around it. Text that is not written
/// there, as in `#[doc = include_str!("..")]`, is left out.
pub(crate) fn documentation(attributes: &[Attribute]) -> String {
    // Each line, and whether it counts for the common indentation: the first
    // one of `/** ... */` does not, as in Python's docstrings.
    let mut lines: Vec<(String, bool)> = Vec::new();
    for attribute in attributes {
        let Meta::NameValue(meta) = &attribute.meta else {
            continue;
        };
        let Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) = ungrouped(meta.value.clone())
        else {
            continue;
        };
        if !meta.path.is_ident("doc") {
            continue;
        }
        let text = text.value();
        match text.split_once('\n') {
            None => lines.push((text, true)),
            Some((first, rest)) => {
                lines.push((first.trim_start().to_owned(), false));
                lines.extend(without_stars(rest).into_iter().map(|line| (line, true)));
            }
        }
    }
    let blank = |line: &str| line.trim().is_empty();
    // In characters: a line may start with a space of several bytes.
    let indentation = lines
        .iter()
        .filter(|(line, counts)| *counts && !blank(line))
        .map(|(line, _)| line.chars().take_while(|c| c.is_whitespace()).count())
        .min()
        .unwrap_or(0);
    let lines: Vec<&str> = lines
        .iter()
        .map(|(line, counts)| match counts {
            _ if blank(line) => "",
            true => {
                let start = line.char_indices().nth(indentation);
                start.map_or("", |(start, _)| &line[start..])
            }
            false => line.as_str(),
        })
        .collect();
    let first = lines.iter().position(|line| !line.is_empty());
    let last = lines.iter().rposition(|line| !line.is_empty());
    match (first, last) {
        (Some(first), Some(last)) => lines[first..=last].join("\n").trim_end().to_owned(),
        _ => String::new(),
    }
}

/// The lines of a `/** ... */` after the first, without the `*` before each
/// when all of them have one.
fn without_stars(rest: &str) -> Vec<String> {
    let lines = || rest.lines().filter(|line| !line.trim().is_empty());
    let starred =
        lines().next().is_some() && lines().all(|line| line.trim_start().starts_with('*'));
    rest.lines()
        .map(|line| match line.trim_start().strip_prefix('*') {
            Some(line) if starred => line.to_owned(),
            _ => line.to_owned(),
        })
        .collect()
}
