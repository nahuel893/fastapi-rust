//! The `/docs` page: Swagger UI, drawn in the browser from `/openapi.json`.

use crate::openapi::OPENAPI_PATH;

/// Where the page is served. Users cannot register a route here.
pub(crate) const DOCS_PATH: &str = "/docs";

/// Swagger UI's assets, from the same CDN and major version FastAPI uses.
const SWAGGER_UI_CSS: &str = "https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css";
const SWAGGER_UI_BUNDLE: &str =
    "https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js";

/// The HTML of the page for an app titled `title`.
///
/// The page is only a shell: Swagger UI's script fetches the OpenAPI document
/// and draws everything in the browser. The title is escaped and goes only in
/// `<title>`, never inside the script, where HTML escaping would not be
/// enough.
pub(crate) fn page(title: &str) -> String {
    let title = escape_html(title);
    format!(
        r##"<!DOCTYPE html>
<html>
<head>
<meta name="viewport" content="width=device-width, initial-scale=1.0">
<link type="text/css" rel="stylesheet" href="{SWAGGER_UI_CSS}">
<title>{title} - Swagger UI</title>
</head>
<body>
<div id="swagger-ui">
</div>
<script src="{SWAGGER_UI_BUNDLE}"></script>
<script>
const ui = SwaggerUIBundle({{
    url: "{OPENAPI_PATH}",
    dom_id: "#swagger-ui",
    layout: "BaseLayout",
    deepLinking: true,
    showExtensions: true,
    showCommonExtensions: true,
    presets: [
        SwaggerUIBundle.presets.apis,
    ],
}})
</script>
</body>
</html>
"##
    )
}

/// Replaces the five characters that can end a text or an attribute value in
/// HTML with their character references, as Python's `html.escape` does.
fn escape_html(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#x27;"),
            other => escaped.push(other),
        }
    }
    escaped
}
