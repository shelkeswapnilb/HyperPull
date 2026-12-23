use crate::security::{generate_session_token, verify_token};
use parking_lot::Mutex;
use std::collections::HashMap;
use std::net::UdpSocket;
use std::time::{Duration, Instant};

pub fn generate_six_digit_pin() -> String {
    let mut b = [0u8; 4];
    let _ = getrandom::getrandom(&mut b);
    let val = u32::from_le_bytes(b) % 1_000_000;
    format!("{val:06}")
}

pub fn detect_lan_ipv4() -> Option<String> {
    let sock = UdpSocket::bind("0.0.0.0:0").ok()?;
    sock.connect("8.8.8.8:80").ok()?;
    let ip = sock.local_addr().ok()?.ip();
    if ip.is_loopback() || ip.is_unspecified() {
        None
    } else {
        Some(ip.to_string())
    }
}

pub struct LanAuthState {
    inner: Mutex<LanAuthInner>,
}

struct LanAuthInner {
    failed_attempts: Vec<Instant>,
    active_tokens: HashMap<String, Instant>,
}

impl LanAuthState {
    pub fn new() -> Self {
        Self {
            inner: Mutex::new(LanAuthInner {
                failed_attempts: Vec::new(),
                active_tokens: HashMap::new(),
            }),
        }
    }

    pub fn authenticate_pin(&self, provided_pin: &str, expected_pin: &str) -> Result<String, &'static str> {
        let mut g = self.inner.lock();
        let now = Instant::now();
        g.failed_attempts
            .retain(|t| now.duration_since(*t) < Duration::from_secs(60));
        if g.failed_attempts.len() >= 5 {
            return Err("Too many failed PIN attempts. Wait 60 seconds and try again.");
        }
        if expected_pin.trim().is_empty() || !verify_token(provided_pin.trim(), expected_pin.trim()) {
            g.failed_attempts.push(now);
            return Err("Invalid 6-digit LAN PIN.");
        }
        let tok = generate_session_token().map_err(|_| "Token generation failed")?;
        if g.active_tokens.len() >= 16 {
            g.active_tokens.clear();
        }
        g.active_tokens.retain(|_, ts| now.duration_since(*ts) < Duration::from_secs(86_400));
        g.active_tokens.insert(tok.clone(), now);
        Ok(tok)
    }

    pub fn verify_remote_token(&self, provided: &str) -> bool {
        if provided.is_empty() {
            return false;
        }
        let mut g = self.inner.lock();
        let now = Instant::now();
        g.active_tokens
            .retain(|_, ts| now.duration_since(*ts) < Duration::from_secs(86_400));
        g.active_tokens.keys().any(|t| verify_token(provided, t))
    }

    pub fn revoke_all(&self) {
        let mut g = self.inner.lock();
        g.active_tokens.clear();
        g.failed_attempts.clear();
    }
}

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1D;
        }
        b >>= 1;
    }
    res
}

fn rs_generator(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    let mut root = 1u8;
    for _ in 0..degree {
        let mut nxt = vec![0u8; poly.len() + 1];
        for (i, &c) in poly.iter().enumerate() {
            nxt[i] ^= c;
            nxt[i + 1] ^= gf_mul(c, root);
        }
        poly = nxt;
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], degree: usize) -> Vec<u8> {
    let gen = rs_generator(degree);
    let mut rem = vec![0u8; degree];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        rem[degree - 1] = 0;
        for i in 0..degree {
            rem[i] ^= gf_mul(gen[i + 1], factor);
        }
    }
    rem
}

fn format_info_bits(ecc_bits: u32, mask: u32) -> u32 {
    let data = (ecc_bits << 3) | mask;
    let mut rem = data;
    for _ in 0..10 {
        rem = (rem << 1) ^ if ((rem >> 9) & 1) != 0 { 0x537 } else { 0 };
    }
    ((data << 10) | rem) ^ 0x5412
}

struct QrVersionSpec {
    size: usize,
    data_cw: usize,
    ecc_cw: usize,
    align: Option<usize>,
}

fn pick_qr_version(byte_len: usize) -> Option<QrVersionSpec> {
    const SPECS: [(usize, usize, usize, usize, Option<usize>); 5] = [
        (17, 21, 19, 7, None),
        (32, 25, 34, 10, Some(18)),
        (53, 29, 55, 15, Some(22)),
        (78, 33, 80, 20, Some(26)),
        (106, 37, 108, 26, Some(30)),
    ];
    for &(cap, size, data_cw, ecc_cw, align) in &SPECS {
        if byte_len <= cap {
            return Some(QrVersionSpec { size, data_cw, ecc_cw, align });
        }
    }
    None
}

pub fn render_qr_svg(text: &str) -> String {
    let bytes = text.as_bytes();
    let Some(spec) = pick_qr_version(bytes.len()) else {
        return String::new();
    };
    let n = spec.size;

    let mut bits: Vec<bool> = Vec::with_capacity(spec.data_cw * 8);
    let push_bits = |vec: &mut Vec<bool>, val: u32, count: usize| {
        for i in (0..count).rev() {
            vec.push(((val >> i) & 1) != 0);
        }
    };
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, bytes.len() as u32, 8);
    for &b in bytes {
        push_bits(&mut bits, b as u32, 8);
    }
    let max_bits = spec.data_cw * 8;
    let term = 4.min(max_bits.saturating_sub(bits.len()));
    push_bits(&mut bits, 0, term);
    while bits.len() % 8 != 0 {
        bits.push(false);
    }

    let mut data_cw: Vec<u8> = Vec::with_capacity(spec.data_cw);
    for chunk in bits.chunks_exact(8) {
        let mut v = 0u8;
        for &bit in chunk {
            v = (v << 1) | if bit { 1 } else { 0 };
        }
        data_cw.push(v);
    }
    let mut pad_toggle = true;
    while data_cw.len() < spec.data_cw {
        data_cw.push(if pad_toggle { 0xEC } else { 0x11 });
        pad_toggle = !pad_toggle;
    }

    let ecc = rs_remainder(&data_cw, spec.ecc_cw);
    let mut all_cw = data_cw;
    all_cw.extend_from_slice(&ecc);

    let mut modules = vec![vec![false; n]; n];
    let mut is_fn = vec![vec![false; n]; n];

    let mut set_fn = |r: usize, c: usize, dark: bool| {
        modules[r][c] = dark;
        is_fn[r][c] = true;
    };

    for &(fr, fc) in &[(0usize, 0usize), (0, n - 7), (n - 7, 0)] {
        for dr in -1isize..=7 {
            for dc in -1isize..=7 {
                let rr = fr as isize + dr;
                let cc = fc as isize + dc;
                if rr >= 0 && rr < n as isize && cc >= 0 && cc < n as isize {
                    let in_box = dr >= 0 && dr <= 6 && dc >= 0 && dc <= 6;
                    let dark = in_box
                        && (dr == 0
                            || dr == 6
                            || dc == 0
                            || dc == 6
                            || ((2..=4).contains(&dr) && (2..=4).contains(&dc)));
                    set_fn(rr as usize, cc as usize, dark);
                }
            }
        }
    }

    for i in 8..(n - 8) {
        let dark = i % 2 == 0;
        set_fn(6, i, dark);
        set_fn(i, 6, dark);
    }

    if let Some(center) = spec.align {
        for dr in -2isize..=2 {
            for dc in -2isize..=2 {
                let dark = dr.abs().max(dc.abs()) != 1;
                set_fn((center as isize + dr) as usize, (center as isize + dc) as usize, dark);
            }
        }
    }

    set_fn(n - 8, 8, true);
    for i in 0..9 {
        if !is_fn[8][i] {
            is_fn[8][i] = true;
        }
        if !is_fn[i][8] {
            is_fn[i][8] = true;
        }
    }
    for i in (n - 8)..n {
        is_fn[8][i] = true;
        is_fn[i][8] = true;
    }

    let mask_id = 0u32;
    let mut bit_idx = 0usize;
    let total_bits = all_cw.len() * 8;
    let mut col = (n as isize) - 1;
    let mut going_up = true;

    while col > 0 {
        if col == 6 {
            col -= 1;
        }
        let rows: Vec<usize> = if going_up {
            (0..n).rev().collect()
        } else {
            (0..n).collect()
        };
        for r in rows {
            for dx in 0..2 {
                let c = (col - dx) as usize;
                if !is_fn[r][c] {
                    let mut dark = false;
                    if bit_idx < total_bits {
                        let byte = all_cw[bit_idx / 8];
                        dark = ((byte >> (7 - (bit_idx % 8))) & 1) != 0;
                        bit_idx += 1;
                    }
                    if (r + c) % 2 == 0 {
                        dark = !dark;
                    }
                    modules[r][c] = dark;
                }
            }
        }
        col -= 2;
        going_up = !going_up;
    }

    let fmt = format_info_bits(0b01, mask_id);
    let bit_at = |pos: usize| ((fmt >> pos) & 1) != 0;
    for i in 0..=5 {
        modules[8][i] = bit_at(14 - i);
    }
    modules[8][7] = bit_at(8);
    modules[8][8] = bit_at(7);
    modules[7][8] = bit_at(6);
    for i in 0..=5 {
        modules[5 - i][8] = bit_at(5 - i);
    }
    for i in 0..7 {
        modules[n - 1 - i][8] = bit_at(14 - i);
    }
    for i in 0..8 {
        modules[8][n - 8 + i] = bit_at(7 - i);
    }

    let quiet = 4usize;
    let vb = n + quiet * 2;
    let mut svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {vb} {vb}\" width=\"184\" height=\"184\" shape-rendering=\"crispEdges\"><rect width=\"{vb}\" height=\"{vb}\" fill=\"#ffffff\"/><path fill=\"#0f172a\" d=\""
    );
    for (r, row) in modules.iter().enumerate() {
        for (c, &dark) in row.iter().enumerate() {
            if dark {
                svg.push_str(&format!("M{} {}h1v1h-1z", c + quiet, r + quiet));
            }
        }
    }
    svg.push_str("\"/></svg>");
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_qr_rs_ecc_iso18004_vectors() {
        let hw_data = [32u8, 91, 11, 120, 209, 114, 220, 77, 67, 64, 236, 17, 236];
        let hw_expected = vec![168u8, 72, 22, 82, 217, 54, 156, 0, 46, 15, 180, 122, 16];
        assert_eq!(rs_remainder(&hw_data, 13), hw_expected);
        assert_eq!(format_info_bits(0b01, 0), 0x77C4);
    }

    #[test]
    fn test_render_qr_svg_lan_url() {
        let svg = render_qr_svg("http://192.168.1.42:49218/");
        assert!(svg.starts_with("<svg"));
        assert!(svg.ends_with("</svg>"));
        assert!(svg.contains("viewBox=\"0 0 33 33\""));
    }

    #[test]
    fn test_lan_pin_auth_and_rate_limit() {
        let auth = LanAuthState::new();
        assert!(auth.authenticate_pin("000000", "123456").is_err());
        let tok = auth.authenticate_pin("123456", "123456").unwrap();
        assert!(auth.verify_remote_token(&tok));
        assert!(!auth.verify_remote_token("wrong"));

        for _ in 0..4 {
            let _ = auth.authenticate_pin("999999", "123456");
        }
        assert!(auth.authenticate_pin("123456", "123456").is_err());
        auth.revoke_all();
        assert!(!auth.verify_remote_token(&tok));
    }
}
