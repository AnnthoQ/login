//! Cliente mínimo de Supabase para el login con Google Authenticator.
//!
//! Llama a las funciones `ath_register`, `ath_confirm` y `ath_login` del
//! proyecto DBL por la API REST (`/rest/v1/rpc/...`). Las peticiones se hacen
//! en un hilo aparte para que la animación no se congele mientras espera.

use serde_json::{json, Value};
use std::{ptr::null_mut, sync::mpsc, thread};

pub const HOST: &str = "pvgdkcadqakfercyguhd.supabase.co";
/// Clave publicable: está pensada para ir dentro de apps cliente. Con ella solo
/// se pueden llamar las tres funciones ath_*; la tabla de usuarios no es legible.
pub const KEY: &str = "sb_publishable_tDrJG5es83T4E2YgECrFZQ_qCNxhiKZ";

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Register,
    Confirm,
    Login,
}

pub enum Req {
    Register(String),
    Confirm(String, String),
    Login(String, String),
}

pub struct Resp {
    pub kind: Kind,
    pub result: Result<Value, String>,
}

pub struct Client {
    tx: mpsc::Sender<Req>,
    pub rx: mpsc::Receiver<Resp>,
}

impl Client {
    pub fn start() -> Client {
        let (tx, req_rx) = mpsc::channel::<Req>();
        let (resp_tx, rx) = mpsc::channel::<Resp>();
        thread::spawn(move || {
            for req in req_rx {
                let (kind, func, body) = match req {
                    Req::Register(u) => (Kind::Register, "ath_register", json!({ "p_username": u })),
                    Req::Confirm(u, c) => (Kind::Confirm, "ath_confirm", json!({ "p_username": u, "p_code": c })),
                    Req::Login(u, c) => (Kind::Login, "ath_login", json!({ "p_username": u, "p_code": c })),
                };
                let result = call(func, body);
                if resp_tx.send(Resp { kind, result }).is_err() {
                    break;
                }
            }
        });
        Client { tx, rx }
    }

    pub fn send(&self, r: Req) {
        let _ = self.tx.send(r);
    }
}

fn call(func: &str, body: Value) -> Result<Value, String> {
    let headers = format!("Content-Type: application/json\r\napikey: {KEY}\r\n");
    let (status, text) = https_post(HOST, &format!("/rest/v1/rpc/{func}"), &headers, &body.to_string())?;
    if status != 200 {
        return Err(format!("HTTP {status}: {text}"));
    }
    serde_json::from_str(&text).map_err(|e| e.to_string())
}

// ---------------------------------------------------------------- HTTPS con WinHTTP
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Cierra el handle de WinHTTP al salir del ámbito.
struct Handle(winapi::um::winhttp::HINTERNET);
impl Drop for Handle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { winapi::um::winhttp::WinHttpCloseHandle(self.0) };
        }
    }
}

fn last_error(what: &str) -> String {
    format!("{what} fallo (error {})", unsafe { winapi::um::errhandlingapi::GetLastError() })
}

/// POST por HTTPS (puerto 443). Devuelve (código HTTP, cuerpo).
fn https_post(host: &str, path: &str, headers: &str, body: &str) -> Result<(u32, String), String> {
    use winapi::um::winhttp::*;
    unsafe {
        let agent = wide("ATH-Access/0.3");
        let session = Handle(WinHttpOpen(agent.as_ptr(), WINHTTP_ACCESS_TYPE_DEFAULT_PROXY, null_mut(), null_mut(), 0));
        if session.0.is_null() {
            return Err(last_error("WinHttpOpen"));
        }
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 10_000, 10_000);

        let host_w = wide(host);
        let connect = Handle(WinHttpConnect(session.0, host_w.as_ptr(), INTERNET_DEFAULT_HTTPS_PORT, 0));
        if connect.0.is_null() {
            return Err(last_error("WinHttpConnect"));
        }

        let (verb, path_w) = (wide("POST"), wide(path));
        let request = Handle(WinHttpOpenRequest(
            connect.0,
            verb.as_ptr(),
            path_w.as_ptr(),
            null_mut(),
            null_mut(),
            null_mut(),
            WINHTTP_FLAG_SECURE,
        ));
        if request.0.is_null() {
            return Err(last_error("WinHttpOpenRequest"));
        }

        let headers_w = wide(headers);
        let mut payload = body.as_bytes().to_vec();
        let len = payload.len() as u32;
        if WinHttpSendRequest(request.0, headers_w.as_ptr(), u32::MAX, payload.as_mut_ptr() as *mut _, len, len, 0) == 0 {
            return Err(last_error("WinHttpSendRequest"));
        }
        if WinHttpReceiveResponse(request.0, null_mut()) == 0 {
            return Err(last_error("WinHttpReceiveResponse"));
        }

        let mut status: u32 = 0;
        let mut size = std::mem::size_of::<u32>() as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null_mut(),
            &mut status as *mut u32 as *mut _,
            &mut size,
            null_mut(),
        );

        let mut out = Vec::new();
        loop {
            let mut avail: u32 = 0;
            if WinHttpQueryDataAvailable(request.0, &mut avail) == 0 {
                return Err(last_error("WinHttpQueryDataAvailable"));
            }
            if avail == 0 {
                break;
            }
            let mut chunk = vec![0u8; avail as usize];
            let mut read: u32 = 0;
            if WinHttpReadData(request.0, chunk.as_mut_ptr() as *mut _, avail, &mut read) == 0 {
                return Err(last_error("WinHttpReadData"));
            }
            out.extend_from_slice(&chunk[..read as usize]);
        }
        Ok((status, String::from_utf8_lossy(&out).into_owned()))
    }
}
