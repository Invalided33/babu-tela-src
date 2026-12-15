//! The pixel loops the compiler did not turn into vector code on its own,
//! written in std::simd (nightly: rust-toolchain.toml). Each runs compiled
//! for AVX2 when the CPU has it, and for x86-64's baseline (SSE2)
//! otherwise, the same code both ways. Measured on a Ryzen 7 5700X3D
//! against the loops they replace, built by the stable compiler:
//!
//! | loop | before | now |
//! | --- | --- | --- |
//! | a 720p camera picture halved (`halve_rgb`) | 706 µs | 77 µs |
//! | its tile, 640x360 RGB to RGBA (`rgb_to_rgba`) | 130 µs | 30 µs |
//! | a 720p video of a message to RGBA (`bgra_to_rgba`) | 731 µs | 84 µs |
//!
//! And on a CPU without AVX2, where the AVX2 kernels of voice/video.rs and
//! voice/av1.rs cannot run: a 1080p screen halved (`halve_bgra`) 1932 µs →
//! 127 µs, 640x360 of it to RGBA 179 µs → 54 µs, a 1080p AV1 picture to
//! RGBA (`i420_row`) 8.4 ms → 1.8 ms. With AVX2 those kernels stay: these
//! were no faster than them.

use std::simd::prelude::*;

/// The rounding average of bytes, `(a + b + 1) / 2`: LLVM makes this one
/// `pavgb`.
#[inline(always)]
fn avg<const N: usize>(a: Simd<u8, N>, b: Simd<u8, N>) -> Simd<u8, N> {
    ((a.cast::<u16>() + b.cast::<u16>() + Simd::splat(1)) >> Simd::splat(1)).cast::<u8>()
}

// ---------------------------------------------------------------- halving

/// BGRA (or RGBA) halved into `out` by averaging 2x2 blocks: the two rows
/// first, then the two pixels, as voice/video.rs `halve_bgra_avx2` rounds
/// it (exactly what it gives), 8 pixels at a time. `out` holds
/// `(w / 2) * (h / 2)` pixels.
pub fn halve_bgra(src: &[u8], w: usize, h: usize, out: &mut [u8]) {
    let (dw, dh) = (w / 2, h / 2);
    let (sr, dr) = (w * 4, dw * 4);
    for y in 0..dh {
        let r0 = &src[2 * y * sr..][..sr];
        let r1 = &src[(2 * y + 1) * sr..][..sr];
        let o = &mut out[y * dr..][..dr];
        let mut x = 0;
        while x + 8 <= dw {
            let i = x * 8;
            let v0 = avg(
                u8x32::from_slice(&r0[i..i + 32]),
                u8x32::from_slice(&r1[i..i + 32]),
            );
            let v1 = avg(
                u8x32::from_slice(&r0[i + 32..i + 64]),
                u8x32::from_slice(&r1[i + 32..i + 64]),
            );
            // The even pixels and the odd ones apart, as 32-bit lanes.
            let (even, odd) = u32x8::from_ne_bytes(v0).deinterleave(u32x8::from_ne_bytes(v1));
            avg(even.to_ne_bytes(), odd.to_ne_bytes()).copy_to_slice(&mut o[x * 4..x * 4 + 32]);
            x += 8;
        }
        while x < dw {
            for c in 0..4 {
                let p = |r: &[u8], dx: usize| u32::from(r[(2 * x + dx) * 4 + c]);
                o[x * 4 + c] = ((p(r0, 0) + p(r0, 1) + p(r1, 0) + p(r1, 1) + 2) / 4) as u8;
            }
            x += 1;
        }
    }
}

/// For 16 RGB pixels, where the first byte of each pair's channels is
/// (`second`: the second pixel's), in a 96-byte window read as two
/// overlapping halves of 64: bytes 0 to 63, then 32 to 95.
const fn rgb_pairs(second: bool) -> [usize; 48] {
    let mut idx = [0usize; 48];
    let mut k = 0;
    while k < 16 {
        let mut c = 0;
        while c < 3 {
            let i = 6 * k + c + if second { 3 } else { 0 };
            idx[3 * k + c] = if i < 64 { i } else { i + 32 };
            c += 1;
        }
        k += 1;
    }
    idx
}
const FIRST: [usize; 48] = rgb_pairs(false);
const SECOND: [usize; 48] = rgb_pairs(true);

/// RGB (3 bytes a pixel, the camera's) halved into `out`, rounded as
/// `halve_bgra` rounds: the two rows averaged into a row of their own,
/// then each pair of pixels of it, 16 at a time.
#[inline(always)]
fn halve_rgb_body(src: &[u8], w: usize, h: usize, out: &mut [u8]) {
    let (dw, dh) = (w / 2, h / 2);
    let (sr, dr) = (w * 3, dw * 3);
    let used = dw * 6;
    // The two rows averaged, with room for the last window's reach.
    let mut rows = vec![0u8; used + 64];
    for y in 0..dh {
        let r0 = &src[2 * y * sr..][..sr];
        let r1 = &src[(2 * y + 1) * sr..][..sr];
        let o = &mut out[y * dr..][..dr];
        let mut i = 0;
        while i + 32 <= used {
            avg(
                u8x32::from_slice(&r0[i..i + 32]),
                u8x32::from_slice(&r1[i..i + 32]),
            )
            .copy_to_slice(&mut rows[i..i + 32]);
            i += 32;
        }
        while i < used {
            rows[i] = ((u16::from(r0[i]) + u16::from(r1[i]) + 1) >> 1) as u8;
            i += 1;
        }
        let mut x = 0;
        while x + 16 <= dw {
            let j = 6 * x;
            let a = u8x64::from_slice(&rows[j..j + 64]);
            let b = u8x64::from_slice(&rows[j + 32..j + 96]);
            let first: Simd<u8, 48> = simd_swizzle!(a, b, FIRST);
            let second: Simd<u8, 48> = simd_swizzle!(a, b, SECOND);
            avg(first, second).copy_to_slice(&mut o[3 * x..3 * x + 48]);
            x += 16;
        }
        while x < dw {
            for c in 0..3 {
                let (p, q) = (u16::from(rows[6 * x + c]), u16::from(rows[6 * x + 3 + c]));
                o[3 * x + c] = ((p + q + 1) >> 1) as u8;
            }
            x += 1;
        }
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn halve_rgb_avx2(src: &[u8], w: usize, h: usize, out: &mut [u8]) {
    halve_rgb_body(src, w, h, out);
}

pub fn halve_rgb(src: &[u8], w: usize, h: usize, out: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2.
        unsafe { halve_rgb_avx2(src, w, h, out) };
        return;
    }
    halve_rgb_body(src, w, h, out);
}

// ---------------------------------------------------------------- to RGBA

/// Within each pixel, the first and third bytes swapped; the fourth one
/// from the second vector (255s): BGRA or BGRX to opaque RGBA.
const SWAP_RB: [usize; 32] = {
    let mut idx = [0usize; 32];
    let mut p = 0;
    while p < 8 {
        idx[4 * p] = 4 * p + 2;
        idx[4 * p + 1] = 4 * p + 1;
        idx[4 * p + 2] = 4 * p;
        idx[4 * p + 3] = 32;
        p += 1;
    }
    idx
};

#[inline(always)]
fn bgra_to_rgba_body(src: &[u8], dst: &mut [u8]) {
    let n = dst.len().min(src.len()) / 4 * 4;
    let opaque = u8x32::splat(255);
    let mut i = 0;
    while i + 32 <= n {
        let px = u8x32::from_slice(&src[i..i + 32]);
        simd_swizzle!(px, opaque, SWAP_RB).copy_to_slice(&mut dst[i..i + 32]);
        i += 32;
    }
    while i < n {
        dst[i..i + 4].copy_from_slice(&[src[i + 2], src[i + 1], src[i], 255]);
        i += 4;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn bgra_to_rgba_avx2(src: &[u8], dst: &mut [u8]) {
    bgra_to_rgba_body(src, dst);
}

/// BGRA or BGRX pixels into opaque RGBA ones (egui's Color32 as bytes),
/// as many as both hold.
pub fn bgra_to_rgba(src: &[u8], dst: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2.
        unsafe { bgra_to_rgba_avx2(src, dst) };
        return;
    }
    bgra_to_rgba_body(src, dst);
}

/// 8 RGB pixels (24 bytes) spread into 8 RGBA ones, the fourth byte of
/// each from the second vector (255s).
const SPREAD_RGB: [usize; 32] = {
    let mut idx = [0usize; 32];
    let mut p = 0;
    while p < 8 {
        idx[4 * p] = 3 * p;
        idx[4 * p + 1] = 3 * p + 1;
        idx[4 * p + 2] = 3 * p + 2;
        idx[4 * p + 3] = 32;
        p += 1;
    }
    idx
};

#[inline(always)]
fn rgb_to_rgba_body(src: &[u8], dst: &mut [u8]) {
    let n = (dst.len() / 4).min(src.len() / 3);
    let opaque = u8x32::splat(255);
    let mut i = 0;
    // A load of 32 bytes reaches 8 past the 24 it uses.
    while i + 8 <= n && 3 * i + 32 <= src.len() {
        let px = u8x32::from_slice(&src[3 * i..3 * i + 32]);
        simd_swizzle!(px, opaque, SPREAD_RGB).copy_to_slice(&mut dst[4 * i..4 * i + 32]);
        i += 8;
    }
    while i < n {
        dst[4 * i..4 * i + 4].copy_from_slice(&[src[3 * i], src[3 * i + 1], src[3 * i + 2], 255]);
        i += 1;
    }
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2")]
fn rgb_to_rgba_avx2(src: &[u8], dst: &mut [u8]) {
    rgb_to_rgba_body(src, dst);
}

/// RGB pixels (the camera's) into opaque RGBA ones, as many as both hold.
pub fn rgb_to_rgba(src: &[u8], dst: &mut [u8]) {
    #[cfg(target_arch = "x86_64")]
    if std::arch::is_x86_feature_detected!("avx2") {
        // SAFETY: the CPU has AVX2.
        unsafe { rgb_to_rgba_avx2(src, dst) };
        return;
    }
    rgb_to_rgba_body(src, dst);
}

// ---------------------------------------------------------------- I420

/// Each chroma sample twice: two pixels share it.
const TWICE: [usize; 16] = [0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7];

/// voice/av1.rs `pixel` (BT.601, limited range, in integers scaled by
/// 256) 16 pixels at a time, each 32-bit lane one RGBA pixel. Returns how
/// many pixels of the row it did, a multiple of 16; `pixel` does the rest.
/// `y` and `out` hold one row (`out` 4 bytes a pixel), `u` and `v` its
/// chroma.
pub fn i420_row(y: &[u8], u: &[u8], v: &[u8], out: &mut [u8]) -> usize {
    let w = y.len().min(out.len() / 4);
    let k = i32x16::splat;
    let mut x = 0;
    while x + 16 <= w && x / 2 + 8 <= u.len().min(v.len()) {
        let luma: i32x16 = u8x16::from_slice(&y[x..x + 16]).cast();
        let cb = u8x8::from_slice(&u[x / 2..x / 2 + 8]);
        let cr = u8x8::from_slice(&v[x / 2..x / 2 + 8]);
        let d = simd_swizzle!(cb, TWICE).cast::<i32>() - k(128);
        let e = simd_swizzle!(cr, TWICE).cast::<i32>() - k(128);
        let c = (luma - k(16)) * k(298);
        let clip = |x: i32x16| {
            ((x + k(128)) >> k(8))
                .simd_clamp(k(0), k(255))
                .cast::<u32>()
        };
        let r = clip(c + k(409) * e);
        let g = clip(c - k(100) * d - k(208) * e);
        let b = clip(c + k(516) * d);
        let shift = u32x16::splat;
        let px = r | (g << shift(8)) | (b << shift(16)) | shift(0xff00_0000);
        px.to_le_bytes().copy_to_slice(&mut out[x * 4..x * 4 + 64]);
        x += 16;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every byte of every pixel apart from the others, so a mix-up shows.
    fn picture(w: usize, h: usize, bpp: usize) -> Vec<u8> {
        (0..w * h * bpp)
            .map(|i| {
                let (p, c) = (i / bpp, i % bpp);
                let (x, y) = (p % w, p / w);
                ((x * (13 + 16 * c) + y * (7 + 4 * c) + c * 91) & 0xff) as u8
            })
            .collect()
    }

    /// What `halve_bgra` and `halve_rgb` give, by hand: the rows first,
    /// then the pixels, each rounded up from a half.
    fn halved(src: &[u8], w: usize, h: usize, bpp: usize) -> Vec<u8> {
        let a = |p: u16, q: u16| (p + q + 1) >> 1;
        let (dw, dh) = (w / 2, h / 2);
        let mut out = vec![0u8; dw * dh * bpp];
        for y in 0..dh {
            for x in 0..dw {
                for c in 0..bpp {
                    let at = |dx: usize, dy: usize| {
                        u16::from(src[((2 * y + dy) * w + 2 * x + dx) * bpp + c])
                    };
                    let (left, right) = (a(at(0, 0), at(0, 1)), a(at(1, 0), at(1, 1)));
                    out[(y * dw + x) * bpp + c] = a(left, right) as u8;
                }
            }
        }
        out
    }

    // Sizes with the vector loops' tails, and a whole 1080p.
    const SIZES: [(usize, usize); 6] = [(2, 2), (16, 2), (34, 4), (50, 6), (162, 60), (1920, 1080)];

    #[test]
    fn rgb_halves_as_bgra_does_with_and_without_avx2() {
        for (w, h) in SIZES {
            let src = picture(w, h, 3);
            let want = halved(&src, w, h, 3);
            let mut got = vec![0u8; want.len()];
            halve_rgb(&src, w, h, &mut got);
            assert_eq!(got, want, "{w}x{h}");
            let mut base = vec![0u8; want.len()];
            halve_rgb_body(&src, w, h, &mut base);
            assert_eq!(base, want, "{w}x{h} sem AVX2");
        }
    }

    #[test]
    fn bgra_halves_as_the_avx2_kernel_does() {
        for (w, h) in SIZES {
            let src = picture(w, h, 4);
            let want = halved(&src, w, h, 4);
            let mut got = vec![0u8; want.len()];
            halve_bgra(&src, w, h, &mut got);
            // The 2x2 blocks a scalar tail does are rounded exactly.
            let exact = |i: usize| {
                let (p, c) = (i / 4, i % 4);
                let (x, y) = (p % (w / 2), p / (w / 2));
                let at =
                    |dx: usize, dy: usize| u32::from(src[((2 * y + dy) * w + 2 * x + dx) * 4 + c]);
                ((at(0, 0) + at(1, 0) + at(0, 1) + at(1, 1) + 2) / 4) as u8
            };
            for (i, (g, v)) in got.iter().zip(&want).enumerate() {
                let tail = (i / 4) % (w / 2) >= (w / 2) / 8 * 8;
                assert_eq!(*g, if tail { exact(i) } else { *v }, "{w}x{h}, byte {i}");
            }
        }
    }

    #[test]
    fn rgba_comes_out_opaque_with_and_without_avx2() {
        for n in [1usize, 7, 8, 9, 31, 33, 640 * 360] {
            let bgra = picture(n, 1, 4);
            let rgb = picture(n, 1, 3);
            let want_bgra: Vec<u8> = bgra
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], 255])
                .collect();
            let want_rgb: Vec<u8> = rgb
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|p| [p[0], p[1], p[2], 255])
                .collect();
            let (mut a, mut b) = (vec![0u8; 4 * n], vec![0u8; 4 * n]);
            bgra_to_rgba(&bgra, &mut a);
            bgra_to_rgba_body(&bgra, &mut b);
            assert_eq!((&a, &b), (&want_bgra, &want_bgra), "BGRA, {n}");
            rgb_to_rgba(&rgb, &mut a);
            rgb_to_rgba_body(&rgb, &mut b);
            assert_eq!((&a, &b), (&want_rgb, &want_rgb), "RGB, {n}");
        }
    }
}
