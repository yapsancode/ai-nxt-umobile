//! Replay-compatible neighbour repulsion. The established Windows replay uses the FMA
//! branch of AMD's exp kernel. Use that same operation order even on hosts without FMA
//! instructions; `mul_add` specifies a single rounding. This is only the normal-range
//! kernel needed for pedestrian distances, not a general replacement for `f64::exp`.
//! Source: amd/win-libm @ 6121d02aef0c775947d5dc655d7fc4ccfe2144ab,
//! exp.asm and two_to_jby64_head_tail_table.asm (license below).

// MIT License
// -----------
//
// Copyright (c) 2002-2019 Advanced Micro Devices, Inc.
//
// Permission is hereby granted, free of charge, to any person obtaining a copy
// of this Software and associated documentation files (the "Software"), to deal
// in the Software without restriction, including without limitation the rights
// to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
// copies of the Software, and to permit persons to whom the Software is
// furnished to do so, subject to the following conditions:
//
// The above copyright notice and this permission notice shall be included in
// all copies or substantial portions of the Software.
//
// THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
// IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
// FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
// AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
// LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
// OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN
// THE SOFTWARE.

pub(super) fn repulsion_exp(x: f64) -> f64 {
    // The distance cutoff and person radius keep the argument between -9 and 4.
    // If the model changes, keep out-of-range/exceptional handling portable too.
    if !(-16.0..=16.0).contains(&x) {
        return libm::exp(x);
    }
    if x.abs() <= 1.0 / (1 << 26) as f64 {
        return 1.0 + x;
    }
    // x = n * ln(2)/64 + r; split ln(2)/64 so the remainder retains precision.
    let n = (x * f64::from_bits(0x40571547652b82fe)) as i32;
    let dn = f64::from(n);
    let r = dn.mul_add(f64::from_bits(0xbf862e42fefa0000), x) + dn * f64::from_bits(0xbd1cf79abc9e3b39);
    let p = (1.0_f64 / 720.0)
        .mul_add(r, 1.0 / 120.0)
        .mul_add(r, 1.0 / 24.0)
        .mul_add(r, 1.0 / 6.0)
        .mul_add(r, 0.5);
    let q = (r * r).mul_add(p, r); // exp(r) - 1
    let (hi, lo) = POW2_64[(n & 63) as usize];
    let (hi, lo) = (f64::from_bits(hi), f64::from_bits(lo));
    let scale = f64::from_bits(((1023 + (n >> 6)) as u64) << 52);
    (((hi + lo) * q + lo) + hi) * scale
}

// High/low parts of 2^(j/64). Bit patterns keep the split independent of the host.
const POW2_64: [(u64, u64); 64] = [
    (0x3ff0000000000000, 0x0000000000000000),
    (0x3ff02c9a30000000, 0x3e6cef00c1dcdef9),
    (0x3ff059b0d0000000, 0x3e48ac2ba1d73e2a),
    (0x3ff0874510000000, 0x3e60eb37901186be),
    (0x3ff0b55860000000, 0x3e69f3121ec53172),
    (0x3ff0e3ec30000000, 0x3e469e8d10103a17),
    (0x3ff11301d0000000, 0x3df25b50a4ebbf1a),
    (0x3ff1429aa0000000, 0x3e6d525bbf668203),
    (0x3ff172b830000000, 0x3e68faa2f5b9bef9),
    (0x3ff1a35be0000000, 0x3e66df96ea796d31),
    (0x3ff1d48730000000, 0x3e368b9aa7805b80),
    (0x3ff2063b80000000, 0x3e60c519ac771dd6),
    (0x3ff2387a60000000, 0x3e6ceac470cd83f5),
    (0x3ff26b4560000000, 0x3e5789f37495e99c),
    (0x3ff29e9df0000000, 0x3e547f7b84b09745),
    (0x3ff2d285a0000000, 0x3e5b900c2d002475),
    (0x3ff306fe00000000, 0x3e64636e2a5bd1ab),
    (0x3ff33c08b0000000, 0x3e4320b7fa64e430),
    (0x3ff371a730000000, 0x3e5ceaa72a9c5154),
    (0x3ff3a7db30000000, 0x3e53967fdba86f24),
    (0x3ff3dea640000000, 0x3e682468446b6824),
    (0x3ff4160a20000000, 0x3e3f72e29f84325b),
    (0x3ff44e0860000000, 0x3e18624b40c4dbd0),
    (0x3ff486a2b0000000, 0x3e5704f3404f068e),
    (0x3ff4bfdad0000000, 0x3e54d8a89c750e5e),
    (0x3ff4f9b270000000, 0x3e5a74b29ab4cf62),
    (0x3ff5342b50000000, 0x3e5a753e077c2a0f),
    (0x3ff56f4730000000, 0x3e5ad49f699bb2c0),
    (0x3ff5ab07d0000000, 0x3e6a90a852b19260),
    (0x3ff5e76f10000000, 0x3e56b48521ba6f93),
    (0x3ff6247eb0000000, 0x3e0d2ac258f87d03),
    (0x3ff6623880000000, 0x3e42a91124893ecf),
    (0x3ff6a09e60000000, 0x3e59fcef32422cbe),
    (0x3ff6dfb230000000, 0x3e68ca345de441c5),
    (0x3ff71f75e0000000, 0x3e61d8bee7ba46e1),
    (0x3ff75feb50000000, 0x3e59099f22fdba6a),
    (0x3ff7a11470000000, 0x3e4f580c36bea881),
    (0x3ff7e2f330000000, 0x3e5b3d398841740a),
    (0x3ff8258990000000, 0x3e62999c25159f11),
    (0x3ff868d990000000, 0x3e668925d901c83b),
    (0x3ff8ace540000000, 0x3e415506dadd3e2a),
    (0x3ff8f1ae90000000, 0x3e622aee6c57304e),
    (0x3ff93737b0000000, 0x3e29b8bc9e8a0387),
    (0x3ff97d8290000000, 0x3e6fbc9c9f173d24),
    (0x3ff9c49180000000, 0x3e451f8480e3e235),
    (0x3ffa0c6670000000, 0x3e66bbcac96535b5),
    (0x3ffa5503b0000000, 0x3e41f12ae45a1224),
    (0x3ffa9e6b50000000, 0x3e55e7f6fd0fac90),
    (0x3ffae89f90000000, 0x3e62b5a75abd0e69),
    (0x3ffb33a2b0000000, 0x3e609e2bf5ed7fa1),
    (0x3ffb7f76f0000000, 0x3e47daf237553d84),
    (0x3ffbcc1e90000000, 0x3e12f074891ee83d),
    (0x3ffc199bd0000000, 0x3e6b0aa538444196),
    (0x3ffc67f120000000, 0x3e6cafa29694426f),
    (0x3ffcb720d0000000, 0x3e69df20d22a0797),
    (0x3ffd072d40000000, 0x3e640f12f71a1e45),
    (0x3ffd5818d0000000, 0x3e69f7490e4bb40b),
    (0x3ffda9e600000000, 0x3e4ed9942b84600d),
    (0x3ffdfc9730000000, 0x3e4bdcdaf5cb4656),
    (0x3ffe502ee0000000, 0x3e5e2cffd89cf44c),
    (0x3ffea4afa0000000, 0x3e452486cc2c7b9d),
    (0x3ffefa1be0000000, 0x3e6cc2b44eee3fa4),
    (0x3fff507650000000, 0x3e66dc8a80ce9f09),
    (0x3fffa7c180000000, 0x3e39e90d82e90a7e),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repulsion_matches_the_reference_replay_and_exponential_curve() {
        // Actual argument from agents 49/50 at t=2.4 s, and its Windows reference result.
        assert_eq!(
            repulsion_exp(f64::from_bits(0xc0219e5983725adc)).to_bits(),
            0x3f23930f771050c8
        );
        for i in -9000..=4000 {
            let x = f64::from(i) / 1000.0;
            assert!(
                repulsion_exp(x).to_bits().abs_diff(libm::exp(x).to_bits()) <= 2,
                "x={x}"
            );
        }
    }
}
