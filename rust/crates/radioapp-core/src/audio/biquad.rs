use std::f64::consts::PI;

/// Numerically stable stereo biquad filter (Transposed Direct Form II).
#[derive(Debug, Clone)]
pub struct StereoBiquadFilter {
    b0: f64,
    b1: f64,
    b2: f64,
    a1: f64,
    a2: f64,
    z1_l: f64,
    z2_l: f64,
    z1_r: f64,
    z2_r: f64,
}

impl Default for StereoBiquadFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl StereoBiquadFilter {
    pub fn new() -> Self {
        Self {
            b0: 1.0,
            b1: 0.0,
            b2: 0.0,
            a1: 0.0,
            a2: 0.0,
            z1_l: 0.0,
            z2_l: 0.0,
            z1_r: 0.0,
            z2_r: 0.0,
        }
    }

    pub fn set_coefficients(&mut self, b0: f64, b1: f64, b2: f64, mut a0: f64, a1: f64, a2: f64) {
        if a0.abs() < 1e-12 {
            a0 = 1.0;
        }
        self.b0 = b0 / a0;
        self.b1 = b1 / a0;
        self.b2 = b2 / a0;
        self.a1 = a1 / a0;
        self.a2 = a2 / a0;
    }

    pub fn configure_low_pass(&mut self, sample_rate: f64, cutoff_hz: f64, q: f64) {
        let clamped_hz = cutoff_hz.clamp(20.0, sample_rate * 0.45);
        let w0 = 2.0 * PI * clamped_hz / sample_rate;
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / (2.0 * q);
        let b0 = (1.0 - cos_w) * 0.5;
        let b1 = 1.0 - cos_w;
        let b2 = (1.0 - cos_w) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn configure_high_pass(&mut self, sample_rate: f64, cutoff_hz: f64, q: f64) {
        let clamped_hz = cutoff_hz.clamp(20.0, sample_rate * 0.45);
        let w0 = 2.0 * PI * clamped_hz / sample_rate;
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / (2.0 * q);
        let b0 = (1.0 + cos_w) * 0.5;
        let b1 = -(1.0 + cos_w);
        let b2 = (1.0 + cos_w) * 0.5;
        let a0 = 1.0 + alpha;
        let a1 = -2.0 * cos_w;
        let a2 = 1.0 - alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn configure_high_shelf(&mut self, sample_rate: f64, freq_hz: f64, gain_db: f64, q: f64) {
        let a = 10.0_f64.powf(gain_db / 40.0);
        let w0 = 2.0 * PI * freq_hz.clamp(20.0, sample_rate * 0.45) / sample_rate;
        let cos_w = w0.cos();
        let sin_w = w0.sin();
        let alpha = sin_w / (2.0 * q);
        let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;

        let b0 = a * ((a + 1.0) + (a - 1.0) * cos_w + two_sqrt_a_alpha);
        let b1 = -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w);
        let b2 = a * ((a + 1.0) + (a - 1.0) * cos_w - two_sqrt_a_alpha);
        let a0 = (a + 1.0) - (a - 1.0) * cos_w + two_sqrt_a_alpha;
        let a1 = 2.0 * ((a - 1.0) - (a + 1.0) * cos_w);
        let a2 = (a + 1.0) - (a - 1.0) * cos_w - two_sqrt_a_alpha;
        self.set_coefficients(b0, b1, b2, a0, a1, a2);
    }

    pub fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    #[inline]
    pub fn process_frame(&mut self, in_l: f64, in_r: f64) -> (f64, f64) {
        let out_l = self.b0 * in_l + self.z1_l;
        self.z1_l = self.b1 * in_l - self.a1 * out_l + self.z2_l;
        self.z2_l = self.b2 * in_l - self.a2 * out_l;

        let out_r = self.b0 * in_r + self.z1_r;
        self.z1_r = self.b1 * in_r - self.a1 * out_r + self.z2_r;
        self.z2_r = self.b2 * in_r - self.a2 * out_r;

        (out_l, out_r)
    }
}

/// ITU-R BS.1770-4 / EBU R128 K-weighting filter (Stage 1 shelf + Stage 2 RLB high-pass).
#[derive(Debug, Clone)]
pub struct EbuR128KWeightingFilter {
    stage1_shelf: StereoBiquadFilter,
    stage2_high_pass: StereoBiquadFilter,
}

impl EbuR128KWeightingFilter {
    pub fn new(sample_rate: u32) -> Self {
        let mut stage1_shelf = StereoBiquadFilter::new();
        let mut stage2_high_pass = StereoBiquadFilter::new();

        if sample_rate == 48_000 {
            stage1_shelf.set_coefficients(
                1.53512485958697,
                -2.69169618940638,
                1.19839281085285,
                1.0,
                -1.69065929318241,
                0.73248077421585,
            );
            stage2_high_pass.set_coefficients(
                1.0,
                -2.0,
                1.0,
                1.0,
                -1.99004745483398,
                0.99007225036621,
            );
        } else {
            let sr = sample_rate as f64;
            const F0: f64 = 1681.974450955533;
            const G_DB: f64 = 3.999843853973347;
            const Q: f64 = 0.7071752369554196;
            let k = (PI * F0 / sr).tan();
            let vh = 10.0_f64.powf(G_DB / 20.0);
            let vb = vh.powf(0.4996667741545416);
            let a0 = 1.0 + k / Q + k * k;
            let b0 = (vh + vb * k / Q + k * k) / a0;
            let b1 = 2.0 * (k * k - vh) / a0;
            let b2 = (vh - vb * k / Q + k * k) / a0;
            let a1 = 2.0 * (k * k - 1.0) / a0;
            let a2 = (1.0 - k / Q + k * k) / a0;
            stage1_shelf.set_coefficients(b0, b1, b2, 1.0, a1, a2);

            const F_HP: f64 = 38.13547087602444;
            const Q_HP: f64 = 0.5003270373238773;
            let k2 = (PI * F_HP / sr).tan();
            let a0_hp = 1.0 + k2 / Q_HP + k2 * k2;
            stage2_high_pass.set_coefficients(
                1.0 / a0_hp,
                -2.0 / a0_hp,
                1.0 / a0_hp,
                1.0,
                2.0 * (k2 * k2 - 1.0) / a0_hp,
                (1.0 - k2 / Q_HP + k2 * k2) / a0_hp,
            );
        }

        Self {
            stage1_shelf,
            stage2_high_pass,
        }
    }

    pub fn reset(&mut self) {
        self.stage1_shelf.reset();
        self.stage2_high_pass.reset();
    }

    #[inline]
    pub fn process_frame(&mut self, in_l: f32, in_r: f32) -> (f64, f64) {
        let (mid_l, mid_r) = self.stage1_shelf.process_frame(in_l as f64, in_r as f64);
        self.stage2_high_pass.process_frame(mid_l, mid_r)
    }
}

/// 4th-order Linkwitz-Riley (LR24) stereo crossover: Low + High sum to flat unity magnitude.
#[derive(Debug, Clone)]
pub struct LinkwitzRileyCrossover {
    lp1: StereoBiquadFilter,
    lp2: StereoBiquadFilter,
    hp1: StereoBiquadFilter,
    hp2: StereoBiquadFilter,
    crossover_hz: f64,
}

impl LinkwitzRileyCrossover {
    pub fn new(sample_rate: u32, crossover_hz: f64) -> Self {
        let mut s = Self {
            lp1: StereoBiquadFilter::new(),
            lp2: StereoBiquadFilter::new(),
            hp1: StereoBiquadFilter::new(),
            hp2: StereoBiquadFilter::new(),
            crossover_hz: 180.0,
        };
        s.configure(sample_rate, crossover_hz);
        s
    }

    pub fn crossover_hz(&self) -> f64 {
        self.crossover_hz
    }

    pub fn configure(&mut self, sample_rate: u32, crossover_hz: f64) {
        self.crossover_hz = crossover_hz.clamp(60.0, 500.0);
        const BUTTERWORTH_Q: f64 = 0.7071067811865476;
        let sr = sample_rate as f64;
        self.lp1.configure_low_pass(sr, self.crossover_hz, BUTTERWORTH_Q);
        self.lp2.configure_low_pass(sr, self.crossover_hz, BUTTERWORTH_Q);
        self.hp1.configure_high_pass(sr, self.crossover_hz, BUTTERWORTH_Q);
        self.hp2.configure_high_pass(sr, self.crossover_hz, BUTTERWORTH_Q);
    }

    pub fn reset(&mut self) {
        self.lp1.reset();
        self.lp2.reset();
        self.hp1.reset();
        self.hp2.reset();
    }

    #[inline]
    pub fn split_frame(&mut self, in_l: f32, in_r: f32) -> (f32, f32, f32, f32) {
        let (l1, r1) = self.lp1.process_frame(in_l as f64, in_r as f64);
        let (l2, r2) = self.lp2.process_frame(l1, r1);
        let (h1, hr1) = self.hp1.process_frame(in_l as f64, in_r as f64);
        let (h2, hr2) = self.hp2.process_frame(h1, hr1);
        (l2 as f32, r2 as f32, h2 as f32, hr2 as f32)
    }
}
