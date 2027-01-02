# TODO

Lo que falta después de la v1 (`v0.1.0`, publicada el 2026-12-07). El
historial de la v1 está en `odd/tasks/rastapi-v1.md`.

## 0. Entorno de esta máquina

- [x] Borrar las 15 worktrees ya mergeadas de `../RastApi-worktrees/` (volvieron con la copia al VPS nuevo; las ramas se conservan)
- [x] Reinstalar Lean (elan 4.5.0, toolchain `v4.36.0`); `lake build` en `proofs/` pasa
- [x] Reinstalar Rust (rustup, stable 1.100.1)
- [x] Instalar rust-anything 5.2.0 (`npm i -g --prefix ~/.npm-global`)
- [x] Correr de nuevo los cuatro chequeos sobre `main`: fmt, clippy `-D warnings`, `cargo test --workspace` (903 tests), rustdoc
- [x] Correr de nuevo la conformance sobre `main` y confirmar la base: 448 de 599 iguales
- [x] Reinstalar `uv` y FastAPI con uvloop y httptools (2026-12-22)
- [ ] Instalar `oha` de forma permanente (`cargo install oha`)
- [ ] Opcional: borrar las ramas `feat/*` y `chore/*` ya mergeadas, locales y remotas

## 1. Brechas de la v1 (versión 0.1.1)

Hecho y publicado como `v0.1.1` (PR #17). Diseño aprobado el 2026-12-22:
`docs/superpowers/specs/2026-12-22-v0.1.1-gaps-design.md`. Explicación en
`docs/guide/15-v1-gaps.md`.

- [x] Todos los errores del body en un 422, con los nombres de Pydantic
- [x] Redirect `307` por la barra final
- [x] C9 y C10 en Lean, con sus tests de propiedades
- [x] Conformance: 496 de 599 iguales (antes 448); los 48 casos coinciden
- [x] Un body válido cuesta lo mismo que en la 0.1.0
- [x] PR, merge y release `v0.1.1` en GitHub
- [x] Repo público con licencia MIT o Apache 2.0, página en GitHub Pages y release `v0.1.2` (2026-12-26)
- [ ] Repetir los benchmarks publicados en la máquina de siempre (Ryzen 5 4600G): los de `docs/benchmarks.md` y `docs/reliability.md` son de la 0.1.0, y el VPS tiene demasiado ruido

## 2. v2: inyección de dependencias (`Depends`)

Decidido el 2026-12-26: las cinco partes, con `#[dependency]` sobre un
`async fn`, para base de datos primero, y también usuario autenticado y
config. La limpieza corre antes de enviar la respuesta.

- [x] Definir el alcance y para qué se va a usar
- [x] Elegir el enfoque
- [x] Escribir el diseño: `docs/superpowers/specs/2026-12-26-v2-depends-design.md`
- [x] Aprobado (2026-12-26). Plan: `docs/superpowers/plans/2026-12-26-v2-depends.md`
- [x] Los parámetros de una dependencia aparecen en OpenAPI y sus 422 se juntan con los del handler
- [x] Sub-dependencias: una dependencia puede depender de otras
- [x] Una sola ejecución por request cuando dos argumentos usan la misma dependencia
- [x] Dependencias con limpieza, antes de enviar la respuesta (el `yield` de FastAPI)
- [x] Reemplazar dependencias en tests (`dependency_overrides`)
- [x] Pruebas en Lean de los algoritmos críticos de la resolución (orden, caché, limpieza)
- [x] Release `v0.2.0` en GitHub (2026-12-29)
- [x] `site/index.html` pasada a la 0.2.0 junto con la release
- [x] Release `v0.2.1` en GitHub (2026-12-29)

## 3. Después de `Depends`

Del diseño de la v1 ("After v1"), en orden aproximado de valor:

- [x] Routers con prefijo y tags (`APIRouter`), opciones por ruta y enums: 0.3.0, aprobado e implementado el 2026-12-30. Diseño: `docs/superpowers/specs/2026-12-30-v0.3.0-routers-design.md`; explicación: `docs/guide/17-routers.md`
- [x] Release `v0.3.0` en GitHub, con `site/index.html` al día (2026-12-30)
- [ ] Seguridad: OAuth2, API keys, JWT
- [ ] Middleware y CORS
- [ ] Parámetros `Form` y `File`
- [ ] Background tasks
- [ ] WebSockets
- [ ] Lifespan events
- [ ] Cliente de tests
- [ ] `/redoc`

## 4. Deuda pendiente

- [x] Empaquetado para crates.io (0.2.1): la macro lleva una copia de `path_template.rs`, un test exige que sea idéntica y CI corre `cargo package`
- [x] Paquetes renombrados a `fastapi-axum` y `fastapi-axum-macros` (elegido el 2026-12-29); el código sigue con `use fastapi_rust::...`
- [ ] Publicar en crates.io como `fastapi-axum`: falta la cuenta del usuario (`cargo login`) y su OK
- [x] En la próxima release, pasar el `Cargo.toml` de `site/index.html` a `fastapi-axum` (el tag `v0.2.1` todavía tiene el nombre viejo)
- [x] Un `f32` del body aceptaba `1e39` y lo guardaba como infinito (0.2.1)
- [ ] Un `static` o `const` en minúsculas llamado `text` o `value`, visible desde un enum, rompe `derive(Schema)`: falta `Span::mixed_site()` en `derive_schema/enums.rs`
- [ ] `description` no recorta los espacios de los bordes, ni la doc se corta en un salto de página, como hace FastAPI
- [ ] Los errores de un enum muestran tal cual los caracteres invisibles (U+200B y otros) que el `repr` de Python escapa

## 5. Migrar un proyecto real de FastAPI

Pedido el 2026-12-30. Una copia de un proyecto abierto que usa FastAPI, migrada
a fastapi-rust: prueba que las respuestas sean iguales y muestra un caso real.

- [x] Investigar proyectos abiertos (2026-12-30). Finalistas, los dos MIT: [Spoolman](https://github.com/Donkie/Spoolman) (producto real, 13.000 líneas, 420 tests por HTTP) y [RealWorld](https://github.com/DataDog/fastapi-realworld-example-app) (2.200 líneas, 157 requests en los tests oficiales)
- [x] Elegir uno con el usuario: Spoolman, empezando por `vendor`, en un repo aparte (2026-12-30)
- [x] Correr el original: sus 638 casos de integración pasan en este VPS
- [x] Piloto `vendor` en `~/projects/spoolman-rs`: 24 de 25 casos de Spoolman y 127 de 137 respuestas idénticas (2026-12-30)
- [x] Subir `spoolman-rs` a GitHub, público: [nahuel893/spoolman-rs](https://github.com/nahuel893/spoolman-rs) (2027-01-02)
- [ ] Migrar `filament`, `field`, `setting` y `spool`
- [ ] Migrar tags, búsqueda, backups, seguridad y WebSockets
- [ ] Comparar las dos versiones con los mismos requests y la misma base, y explicar cada diferencia
- [ ] Lo que le faltó a fastapi-rust en el piloto. Los tres primeros, más `pattern`, validaciones propias, `Sent` y `derive(Params)`, son la 0.4.0: diseño en `docs/superpowers/specs/2027-01-02-v0.4.0-fields-design.md`, falta que el usuario lo apruebe
  - [ ] esquema para mapas (`dict[str, str]`), con los errores de Pydantic
  - [ ] descripción, título y ejemplos en parámetros y campos
  - [ ] restricciones como atributos de `derive(Schema)`
  - [ ] rutas que capturan `/` (`{location:path}`), para `spool`
  - [ ] WebSockets
- [ ] Medir rendimiento de las dos versiones
- [ ] Mostrarlo en el README y en la página
