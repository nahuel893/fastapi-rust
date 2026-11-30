# Step 12: Swagger UI at `/docs`

This step adds the page most FastAPI users open first: interactive
documentation at `/docs`. Every app now serves it, next to `/openapi.json`,
with no code to write:

```bash
cargo run -p fastapi-rust --example hello
# open http://127.0.0.1:8000/docs in a browser
```

## What Swagger UI is

[Swagger UI](https://swagger.io/tools/swagger-ui/) is a JavaScript application
that reads an OpenAPI document and draws it as a web page: one block per path
and method, with its parameters, request body and responses. Each operation
has a "Try it out" button that fills a form, sends the real request to the
server and shows the response. It knows nothing about fastapi-rust; everything it
shows comes from `/openapi.json`. That is the payoff of building the document
since step 2: the page is as good as the document, and every later step that
improves the document improves the page for free.

## The page is only a shell

The HTML that `/docs` serves is under thirty lines. It holds no description of
the API at all:

```html
<link type="text/css" rel="stylesheet" href="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui.css">
<title>fastapi-rust - Swagger UI</title>
...
<div id="swagger-ui">
</div>
<script src="https://cdn.jsdelivr.net/npm/swagger-ui-dist@5/swagger-ui-bundle.js"></script>
<script>
const ui = SwaggerUIBundle({
    url: "/openapi.json",
    dom_id: "#swagger-ui",
    ...
})
</script>
```

The browser loads the page, then Swagger UI's script, then the script fetches
`/openapi.json` and draws the documentation inside `<div id="swagger-ui">`.
The work happens in the browser, in a second request. This keeps the server
side trivial: the page depends only on the app's title, so `into_router`
builds it once and every request gets the same cached bytes, exactly like the
document. It also means the page and the document can never disagree: there is
only one description of the API, and the page reads it live.

The options are FastAPI's: `BaseLayout` (no top bar with a URL field),
`deepLinking` (each operation gets its own URL fragment, so a link can point
at one), and `showExtensions` and `showCommonExtensions` (show `x-` fields and
extra schema keywords such as `pattern`).

## Why the assets come from a CDN

Swagger UI is more than a megabyte of JavaScript and CSS. fastapi-rust does not embed it:
the page loads it from jsDelivr, a public CDN, as FastAPI does. That keeps the
crate small and lets the browser cache the files across every app that uses
the same URL. The URL pins major version 5, so fixes arrive without a release
of fastapi-rust, and a breaking version 6 does not.

The cost is that the page needs that CDN:

- **Offline**, or on a network that blocks jsDelivr, `/docs` loads but stays
  blank. `/openapi.json` still works; any other OpenAPI tool can read it.
- Under a strict **content security policy** (for example
  `script-src 'self'`), the browser refuses the external script and the inline
  one, and the page stays blank too. Allowing it needs
  `https://cdn.jsdelivr.net` in `script-src` and `style-src`, a hash for the
  inline script, and `data:` in `img-src`, because the stylesheet embeds its
  icons as `data:` URLs.
- The browser of whoever opens the page **trusts the CDN** with the code it
  runs on your origin.

This step has no option to move, disable or self-host the page. FastAPI has
them (`FastAPI(docs_url=None)`, then a custom route built with
`get_swagger_ui_html(swagger_js_url=...)`); fastapi-rust will add them when there
is a need. The same goes for mounting: the page asks for `/openapi.json` at the
root of the host, so an app nested under a prefix inside a larger `axum`
router gets a page that fetches the wrong URL.

## Escaping the title

The title set with `.title(..)` is the one value the user controls in the
page. It goes into `<title>`, so it is escaped as HTML first: `&`, `<`, `>`,
`"` and `'` become `&amp;`, `&lt;`, `&gt;`, `&quot;` and `&#x27;`, the same
five characters Python's `html.escape` replaces. Without this, a title such as

```text
</title><script>alert(1)</script>
```

would close the title and run a script on every visit to `/docs`. With it, the
page shows that text literally in the browser tab. Already-escaped text is
escaped again (`&amp;` becomes `&amp;amp;`): the title is plain text, not
HTML.

The title appears nowhere else in the page, and in particular not inside the
`<script>`. HTML escaping protects text and attribute values, but inside a
script the rules are JavaScript's, and a title like `"});alert(1);//` would
need a different kind of escaping. Keeping user text out of the script removes
the problem instead of solving it.

## Reserved like `/openapi.json`

`/docs` is reserved for every method, exactly like `/openapi.json`:
registering it with `get`, `put`, `post`, `delete` or `patch` gives
`RouteError::ReservedPath`, whose message names the page:

```text
GET `/docs`: this path is reserved for the Swagger UI page
```

`POST /docs` gets `405 Method Not Allowed` with `Allow: GET,HEAD`, even when a
parameter route such as `post("/{name}", ..)` could match it, because `axum`
prefers the literal path. `GET /docs/` is a different path and gets `404`.
The page is not an operation of the API, so it is not listed in
`/openapi.json`.

## The same thing in FastAPI

FastAPI builds the same page in `fastapi.openapi.docs.get_swagger_ui_html`,
with the same CDN URLs, the same options and the title
`app.title + " - Swagger UI"`. Differences:

- FastAPI adds a favicon from its own website and an `oauth2RedirectUrl`
  pointing at `/docs/oauth2-redirect`, a second route it serves for OAuth2
  logins in Swagger UI. fastapi-rust has neither: there is no security support yet.
- FastAPI lists a second preset, `SwaggerUIBundle.SwaggerUIStandalonePreset`,
  which does not exist in the bundle and evaluates to `undefined`. fastapi-rust
  leaves it out.
- FastAPI puts the title in the page as it is; fastapi-rust escapes it.
- FastAPI renders the page on each request; fastapi-rust builds it once.
- FastAPI registers `/docs` when the app is created, so a user route at the
  same path is silently never reached; fastapi-rust reports the clash.
- FastAPI also serves ReDoc at `/redoc`, another documentation viewer.
  fastapi-rust does not, for now.

## Running it

```bash
cargo run -p fastapi-rust --example hello
curl -i http://127.0.0.1:8000/docs
```

`curl` shows the HTML shell; a browser shows the documentation.
