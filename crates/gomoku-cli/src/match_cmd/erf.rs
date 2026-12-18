//! The error function, ported from glibc 2.39's
//! `sysdeps/ieee754/dbl-64/s_erf.c` (fdlibm), so that the likelihood of
//! superiority equals Python's `math.erf`, which calls the C library's
//! `erf`, bit for bit on Linux. The constants and the evaluation order
//! (glibc splits the polynomials for instruction-level parallelism) are
//! kept as they are; `exp` is the platform's, as in glibc.
//!
//! Copyright (C) 1993 by Sun Microsystems, Inc. All rights reserved.
//!
//! Developed at SunPro, a Sun Microsystems, Inc. business.
//! Permission to use, copy, modify, and distribute this
//! software is freely granted, provided that this notice
//! is preserved.

#![allow(
    clippy::excessive_precision,
    clippy::unreadable_literal,
    clippy::many_single_char_names,
    clippy::doc_markdown,
    reason = "constants copied verbatim from fdlibm"
)]

const ERX: f64 = 8.45062911510467529297e-01;
const EFX: f64 = 1.28379167095512586316e-01;
const PP0: f64 = 1.28379167095512558561e-01;
const PP1: f64 = -3.25042107247001499370e-01;
const PP2: f64 = -2.84817495755985104766e-02;
const PP3: f64 = -5.77027029648944159157e-03;
const PP4: f64 = -2.37630166566501626084e-05;
const QQ1: f64 = 3.97917223959155352819e-01;
const QQ2: f64 = 6.50222499887672944485e-02;
const QQ3: f64 = 5.08130628187576562776e-03;
const QQ4: f64 = 1.32494738004321644526e-04;
const QQ5: f64 = -3.96022827877536812320e-06;
const PA0: f64 = -2.36211856075265944077e-03;
const PA1: f64 = 4.14856118683748331666e-01;
const PA2: f64 = -3.72207876035701323847e-01;
const PA3: f64 = 3.18346619901161753674e-01;
const PA4: f64 = -1.10894694282396677476e-01;
const PA5: f64 = 3.54783043256182359371e-02;
const PA6: f64 = -2.16637559486879084300e-03;
const QA1: f64 = 1.06420880400844228286e-01;
const QA2: f64 = 5.40397917702171048937e-01;
const QA3: f64 = 7.18286544141962662868e-02;
const QA4: f64 = 1.26171219808761642112e-01;
const QA5: f64 = 1.36370839120290507362e-02;
const QA6: f64 = 1.19844998467991074170e-02;
const RA0: f64 = -9.86494403484714822705e-03;
const RA1: f64 = -6.93858572707181764372e-01;
const RA2: f64 = -1.05586262253232909814e+01;
const RA3: f64 = -6.23753324503260060396e+01;
const RA4: f64 = -1.62396669462573470355e+02;
const RA5: f64 = -1.84605092906711035994e+02;
const RA6: f64 = -8.12874355063065934246e+01;
const RA7: f64 = -9.81432934416914548592e+00;
const SA1: f64 = 1.96512716674392571292e+01;
const SA2: f64 = 1.37657754143519042600e+02;
const SA3: f64 = 4.34565877475229228821e+02;
const SA4: f64 = 6.45387271733267880336e+02;
const SA5: f64 = 4.29008140027567833386e+02;
const SA6: f64 = 1.08635005541779435134e+02;
const SA7: f64 = 6.57024977031928170135e+00;
const SA8: f64 = -6.04244152148580987438e-02;
const RB0: f64 = -9.86494292470009928597e-03;
const RB1: f64 = -7.99283237680523006574e-01;
const RB2: f64 = -1.77579549177547519889e+01;
const RB3: f64 = -1.60636384855821916062e+02;
const RB4: f64 = -6.37566443368389627722e+02;
const RB5: f64 = -1.02509513161107724954e+03;
const RB6: f64 = -4.83519191608651397019e+02;
const SB1: f64 = 3.03380607434824582924e+01;
const SB2: f64 = 3.25792512996573918826e+02;
const SB3: f64 = 1.53672958608443695994e+03;
const SB4: f64 = 3.19985821950859553908e+03;
const SB5: f64 = 2.55305040643316442583e+03;
const SB6: f64 = 4.74528541206955367215e+02;
const SB7: f64 = -2.24409524465858183362e+01;
/// `erf(x)`, as glibc computes it.
#[must_use]
pub fn erf(x: f64) -> f64 {
    let hx = (x.to_bits() >> 32) as u32;
    let neg = hx >> 31 == 1;
    let ix = hx & 0x7fff_ffff;
    if ix >= 0x7ff0_0000 {
        return (if neg { -1.0 } else { 1.0 }) + 1.0 / x;
    }
    if ix < 0x3feb_0000 {
        if ix < 0x3e30_0000 {
            if ix < 0x0080_0000 {
                return 0.0625 * (16.0 * x + (16.0 * EFX) * x);
            }
            return x + EFX * x;
        }
        let z = x * x;
        let r1 = PP0 + z * PP1;
        let z2 = z * z;
        let r2 = PP2 + z * PP3;
        let z4 = z2 * z2;
        let s1 = 1.0 + z * QQ1;
        let s2 = QQ2 + z * QQ3;
        let s3 = QQ4 + z * QQ5;
        let r = r1 + z2 * r2 + z4 * PP4;
        let s = s1 + z2 * s2 + z4 * s3;
        return x + x * (r / s);
    }
    if ix < 0x3ff4_0000 {
        let s = x.abs() - 1.0;
        let p1 = PA0 + s * PA1;
        let s2 = s * s;
        let q1 = 1.0 + s * QA1;
        let s4 = s2 * s2;
        let p2 = PA2 + s * PA3;
        let s6 = s4 * s2;
        let q2 = QA2 + s * QA3;
        let p3 = PA4 + s * PA5;
        let q3 = QA4 + s * QA5;
        let p = p1 + s2 * p2 + s4 * p3 + s6 * PA6;
        let q = q1 + s2 * q2 + s4 * q3 + s6 * QA6;
        return if neg { -ERX - p / q } else { ERX + p / q };
    }
    if ix >= 0x4018_0000 {
        return if neg { 1e-300 - 1.0 } else { 1.0 - 1e-300 };
    }
    let a = x.abs();
    let s = 1.0 / (a * a);
    let (r, big_s) = if ix < 0x4006_db6e {
        let r1 = RA0 + s * RA1;
        let s2 = s * s;
        let t1 = 1.0 + s * SA1;
        let s4 = s2 * s2;
        let r2 = RA2 + s * RA3;
        let s6 = s4 * s2;
        let t2 = SA2 + s * SA3;
        let s8 = s4 * s4;
        let r3 = RA4 + s * RA5;
        let t3 = SA4 + s * SA5;
        let r4 = RA6 + s * RA7;
        let t4 = SA6 + s * SA7;
        (
            r1 + s2 * r2 + s4 * r3 + s6 * r4,
            t1 + s2 * t2 + s4 * t3 + s6 * t4 + s8 * SA8,
        )
    } else {
        let r1 = RB0 + s * RB1;
        let s2 = s * s;
        let t1 = 1.0 + s * SB1;
        let s4 = s2 * s2;
        let r2 = RB2 + s * RB3;
        let s6 = s4 * s2;
        let t2 = SB2 + s * SB3;
        let r3 = RB4 + s * RB5;
        let t3 = SB4 + s * SB5;
        let t4 = SB6 + s * SB7;
        (
            r1 + s2 * r2 + s4 * r3 + s6 * RB6,
            t1 + s2 * t2 + s4 * t3 + s6 * t4,
        )
    };
    let z = f64::from_bits(a.to_bits() & 0xffff_ffff_0000_0000);
    let r = (-z * z - 0.5625).exp() * ((z - a) * (z + a) + r / big_s).exp();
    if neg { r / a - 1.0 } else { 1.0 - r / a }
}

#[cfg(test)]
mod tests {
    use super::erf;

    /// `(x, math.erf(x))` as bits, from CPython 3.14 on glibc 2.39, across
    /// every branch of the function.
    const PYTHON: [(u64, u64); 31] = [
        (0x0000000000000000, 0x0000000000000000),
        (0x8000000000000000, 0x8000000000000000),
        (0x000012688b70e62b, 0x000014c5898977c4),
        (0x3bc79ca10c924223, 0x3bcaa4a230244ae0),
        (0xbe29c511dc3a41df, 0xbe2d13feffa9194b),
        (0x3fd3333333333333, 0x3fd50838881dea0f),
        (0xbfeaffeb074a771d, 0xbfe88d1137c66708),
        (0x3feb000000000000, 0x3fe88d1cd474a2e0),
        (0x3ff0000000000000, 0x3feaf767a741088b),
        (0xbff3d70a3d70a3d7, 0xbfed74c749cb9bf0),
        (0x3ff4000000000000, 0x3fed8865d98abe00),
        (0x4000000000000000, 0x3fefd9ae142795e3),
        (0x4006db6db6db6db7, 0x3fefff90322bb733),
        (0xc006e147ae147ae1, 0xbfefff921b559db7),
        (0x400c000000000000, 0x3feffffe710d565e),
        (0x4017f5c28f5c28f6, 0x3ff0000000000000),
        (0x4018000000000000, 0x3ff0000000000000),
        (0xc01c000000000000, 0xbff0000000000000),
        (0x7ff0000000000000, 0x3ff0000000000000),
        (0xc00b406e054bb0ea, 0xbfeffffcf3694aba),
        (0x3fe2663c4ec83028, 0x3fe2af0518c840a7),
        (0xbffb0ca0962f78b0, 0xbfef764ba1523c85),
        (0x3ff59d88c2534ce0, 0x3fee34bba6fab4fc),
        (0x3ffa265ad11a26c0, 0x3fef557daaddf1cb),
        (0xc01697ae0910484b, 0xbfeffffffffffff4),
        (0xc01950b52b97b9e8, 0xbff0000000000000),
        (0x40118c636f8ccd78, 0x3fefffffffb47c9a),
        (0xc00906f56ed6fd1e, 0xbfefffebb39df81b),
        (0xc00ba12c2881e02c, 0xbfeffffdd2a5da4c),
        (0x4019c60628295596, 0x3ff0000000000000),
        (0xbfd8bda28fbd1c90, 0xbfda9625d74e20c0),
    ];

    #[test]
    fn equals_python_bit_for_bit() {
        for (x, expected) in PYTHON {
            let x = f64::from_bits(x);
            assert_eq!(erf(x).to_bits(), expected, "erf({x:e})");
        }
        assert!(erf(f64::NAN).is_nan());
        assert_eq!(erf(f64::NEG_INFINITY), -1.0);
    }
}
