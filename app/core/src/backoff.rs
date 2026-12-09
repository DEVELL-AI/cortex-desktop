//! Espera crescente entre tentativas de reconexão (backoff exponencial com jitter).
//!
//! O jitter entra como parâmetro (0.0 a 1.0) para o cálculo ser puro e testável;
//! o cliente passa um valor pseudoaleatório.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone)]
pub struct Backoff {
    base: Duration,
    max: Duration,
    attempt: u32,
}

impl Backoff {
    pub fn new(base: Duration, max: Duration) -> Self {
        Self {
            base,
            max: max.max(base),
            attempt: 0,
        }
    }

    /// Padrão do app: 1 s, dobrando até 60 s.
    pub fn standard() -> Self {
        Self::new(Duration::from_secs(1), Duration::from_secs(60))
    }

    /// Próxima espera. Vale entre metade e o total do degrau atual
    /// (`jitter` 0.0 dá a metade, 1.0 dá o total) e nunca passa do máximo.
    pub fn next_delay(&mut self, jitter: f64) -> Duration {
        let jitter = if jitter.is_finite() {
            jitter.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let shift = self.attempt.min(20);
        self.attempt = self.attempt.saturating_add(1);
        let step = self
            .base
            .checked_mul(1u32 << shift)
            .unwrap_or(self.max)
            .min(self.max);
        step.mul_f64(0.5 + 0.5 * jitter)
    }

    /// Chamado quando a conexão deu certo.
    pub fn reset(&mut self) {
        self.attempt = 0;
    }

    pub fn attempts(&self) -> u32 {
        self.attempt
    }
}

/// Jitter barato a partir do relógio (não precisa ser criptográfico).
pub fn clock_jitter() -> f64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0);
    (nanos % 1000) as f64 / 1000.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grows_exponentially_up_to_the_cap() {
        let mut b = Backoff::standard();
        let delays: Vec<u64> = (0..9).map(|_| b.next_delay(1.0).as_secs()).collect();
        assert_eq!(delays, vec![1, 2, 4, 8, 16, 32, 60, 60, 60]);
    }

    #[test]
    fn jitter_picks_between_half_and_full() {
        let mut b = Backoff::standard();
        assert_eq!(b.next_delay(0.0), Duration::from_millis(500));
        assert_eq!(b.next_delay(0.0), Duration::from_secs(1));
        let mut c = Backoff::standard();
        assert_eq!(c.next_delay(0.5), Duration::from_millis(750));
    }

    #[test]
    fn reset_starts_over() {
        let mut b = Backoff::standard();
        for _ in 0..5 {
            b.next_delay(1.0);
        }
        b.reset();
        assert_eq!(b.attempts(), 0);
        assert_eq!(b.next_delay(1.0), Duration::from_secs(1));
    }

    #[test]
    fn never_overflows_after_many_attempts() {
        let mut b = Backoff::standard();
        for _ in 0..500 {
            assert!(b.next_delay(1.0) <= Duration::from_secs(60));
        }
    }

    #[test]
    fn invalid_jitter_is_clamped() {
        let mut b = Backoff::standard();
        assert_eq!(b.next_delay(f64::NAN), Duration::from_secs(1));
        assert_eq!(b.next_delay(-5.0), Duration::from_secs(1));
        assert_eq!(b.next_delay(9.0), Duration::from_secs(4));
    }

    #[test]
    fn clock_jitter_is_in_range() {
        let j = clock_jitter();
        assert!((0.0..1.0).contains(&j));
    }
}
