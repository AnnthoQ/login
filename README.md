# ΔTH // ACCESS

Pantalla de acceso de escritorio para Windows, escrita en Rust: arte ASCII animado
con efecto glitch alrededor del logo ΔTH y un panel de vidrio esmerilado para
iniciar sesión con **Google Authenticator** (TOTP). Las cuentas se guardan en
**Supabase**.

- Ventana sin marco, centrada, con esquinas redondeadas y suavizadas.
- Login con **usuario + código de 6 dígitos** (sin contraseña).
- Registro: se genera un QR para escanear con Google Authenticator y la cuenta se
  activa con el primer código.
- El código se envía solo al escribir el sexto dígito; también se puede pegar con Ctrl+V.

## Controles

| Tecla | Acción |
|---|---|
| Escribir / Ctrl+V | Rellenar el campo activo |
| Tab, ↑ ↓ | Cambiar de campo |
| Enter | Enviar |
| Esc | Volver al login desde el registro; salir desde el login |
| F1 | Cambiar la paleta de grises |
| Arrastrar fuera del panel | Mover la ventana |

## Compilar

Requiere [Rust](https://rustup.rs) (probado con la toolchain `stable-x86_64-pc-windows-gnu`).

```powershell
cargo build --release
```

El ejecutable queda en `target\release\ath_signal.exe`.

Modos de prueba:

```powershell
# captura de una pantalla a un archivo PPM, sin red (login | registro | qr)
ath_signal.exe --shot 5 0 captura.ppm qr
# comprobar la conexión con Supabase (login de un usuario inexistente)
ath_signal.exe --ping
```

## Supabase

El esquema está en [`supabase/schema.sql`](supabase/schema.sql): una tabla
`ath_users` inaccesible desde la API y tres funciones públicas
(`ath_register`, `ath_confirm`, `ath_login`). Los códigos TOTP se calculan dentro
de Postgres con `pgcrypto`, así que el secreto solo sale de la base de datos una
vez, al registrarse.

Protecciones:

- Cada 5 fallos seguidos la cuenta se bloquea durante cada vez más tiempo
  (5 min → 15 min → 1 h → 24 h).
- El login responde igual exista o no el usuario.
- Un código no se puede usar dos veces.
- Los registros sin confirmar caducan a los 10 minutos.

Para usar otro proyecto de Supabase, ejecuta `schema.sql` en él y cambia `HOST` y
`KEY` en [`src/supabase.rs`](src/supabase.rs). `KEY` es la **clave publicable**
(`sb_publishable_...`), pensada para ir dentro de apps cliente: con ella solo se
pueden llamar las tres funciones públicas.

> **Nota:** el login todavía no emite un token de sesión; la respuesta
> `ACCESO OK` solo indica que el código es correcto.
