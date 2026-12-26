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
- [ ] Release `v0.2.0` en GitHub (espera el OK)
- [ ] Junto con la release: pasar `site/index.html` a la 0.2.0 (tag, lista "Ready in", quitar `Depends` de lo que falta, 242 teoremas y 1040 tests). Hasta entonces muestra la 0.1.2, porque el tag no existe

## 3. Después de `Depends`

Del diseño de la v1 ("After v1"), en orden aproximado de valor:

- [ ] Routers con prefijo y tags (`APIRouter`)
- [ ] Seguridad: OAuth2, API keys, JWT
- [ ] Middleware y CORS
- [ ] Parámetros `Form` y `File`
- [ ] Background tasks
- [ ] WebSockets
- [ ] Lifespan events
- [ ] Cliente de tests
- [ ] `/redoc`

## 4. Deuda pendiente

- [ ] Publicar en crates.io: `fastapi-rust-macros` incluye `path_template.rs` con `#[path]` desde fuera de su crate, así que `cargo package` no lo empaqueta. Hace falta un tercer crate compartido o una copia
- [ ] Un `f32` acepta `1e39` y lo guarda como infinito, aunque el schema publica un máximo (viene de la v1; lo encontró la verificación de la 0.1.1)
