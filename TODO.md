# TODO

Lo que falta después de la v1 (`v0.1.0`, publicada el 2026-12-07). El
historial de la v1 está en `odd/tasks/rastapi-v1.md`.

## 0. Entorno de esta máquina

- [x] Borrar las 15 worktrees ya mergeadas de `../RastApi-worktrees/` (las ramas se conservan)
- [x] Reinstalar Lean (elan 4.5.0, toolchain `v4.36.0`); `lake build` en `proofs/` pasa
- [x] Reinstalar Rust (rustup, stable 1.100.1)
- [x] Instalar rust-anything 5.2.0 (`npm i -g --prefix ~/.npm-global`)
- [x] Correr de nuevo los cuatro chequeos sobre `main`: fmt, clippy `-D warnings`, `cargo test --workspace` (903 tests), rustdoc
- [x] Correr de nuevo la conformance sobre `main` y confirmar la base: 448 de 599 iguales
- [ ] Reinstalar lo que piden los benchmarks contra FastAPI: `uv`, FastAPI con uvloop y httptools, `oha`
- [ ] Opcional: borrar las ramas `feat/*` y `chore/*` ya mergeadas, locales y remotas

## 1. Brechas de la v1 (versión 0.1.1)

Las tres son diferencias con FastAPI que la conformance todavía marca como
"not implemented". El objetivo es que se vuelvan coincidencias sin aflojar
ningún caso grabado.

- [ ] Aprobar este diseño
- [ ] Escribir el spec en `docs/superpowers/specs/` y el plan en `docs/superpowers/plans/`

### 1.1 y 1.2: todos los errores del body, con los nombres de error de Pydantic

- [ ] Cuando serde ya rechazó el body (y solo entonces), recorrer el JSON recibido contra el schema del tipo (`T::schema()`) y juntar todos los errores en un solo 422
- [ ] Usar los nombres de FastAPI que aparecen en sus respuestas grabadas: `missing`, `string_type`, `int_parsing`, `int_type`, `int_from_float`, `float_parsing`, `float_type`, `bool_parsing`, `list_type`, `model_attributes_type`, con los mismos mensajes
- [ ] Si el recorrido no encuentra errores (un `Deserialize` escrito a mano o un schema `Any`), devolver el error de serde como hoy
- [ ] Confirmar con benchmarks que un body válido sigue leyéndose una sola vez y sin costo extra

Descartadas:

- Parsear siempre a un `Value` y validar después: es más lento en cada request.
- Un deserializador generado por el derive que junte errores: es mucho código y solo sirve para tipos derivados.

### 1.3: redirect por la barra final

- [ ] Cuando no hay ruta, el fallback 404 prueba el mismo path con la barra final agregada o sacada. Si así encuentra una ruta, responde `307` hacia ella y conserva el query string, igual que Starlette

Descartada: normalizar el path con una capa delante del router. Serviría la
respuesta directamente en vez de redirigir, y eso no es lo que hace FastAPI.

### 1.4: pruebas en Lean, dos algoritmos críticos nuevos

- [ ] C9: el recorrido informa un error si y solo si el valor no cumple el schema, y cada error apunta a un lugar que existe en el body
- [ ] C10: el redirect apunta a una ruta que existe y nunca encadena dos redirects seguidos
- [ ] Cada teorema con su test de propiedades en Rust del mismo nombre

### 1.5: cierre de la 0.1.1

- [ ] TDD: ver el test en rojo antes de cada cambio
- [ ] Verificación adversaria (S12) antes de cerrar
- [ ] Capítulo 15 de la guía (`docs/guide/`)
- [ ] Conformance: los 48 casos de las tres filas (19 + 23 + 6) pasan a coincidir o quedan explicados; cambiar sus filas en `classify.py` y `docs/conformance.md`
- [ ] Benchmarks de rendimiento y fiabilidad de nuevo; actualizar `README.md`
- [ ] PR, merge y release `v0.1.1` en GitHub

## 2. v2: inyección de dependencias (`Depends`)

Propuesta: las cinco partes, con `#[dependency]` sobre un `async fn`, igual
que las route macros del paso 13. Falta tu confirmación.

- [ ] Definir el alcance y para qué se va a usar
- [ ] Elegir el enfoque y escribir el diseño
- [ ] Los parámetros de una dependencia aparecen en OpenAPI y sus 422 se juntan con los del handler
- [ ] Sub-dependencias: una dependencia puede depender de otras
- [ ] Una sola ejecución por request cuando dos argumentos usan la misma dependencia
- [ ] Dependencias con limpieza después de la respuesta (el `yield` de FastAPI)
- [ ] Reemplazar dependencias en tests (`dependency_overrides`)
- [ ] Pruebas en Lean de los algoritmos críticos de la resolución (orden, caché, limpieza)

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
