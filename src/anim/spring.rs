//! Muelle amortiguado de una dimensión.
//!
//! Se parametriza igual que `spring(response:dampingFraction:)` de SwiftUI,
//! que es como Apple describe sus animaciones de sistema:
//!
//! - `response`: duración aproximada de una oscilación, en segundos. Cuanto
//!   menor, más rápido llega al destino.
//! - `damping_fraction`: 1.0 es amortiguamiento crítico (llega sin pasarse),
//!   por debajo de 1.0 rebota (el "bote" del Dock y de la isla dinámica).
//!
//! Internamente es un oscilador de masa 1 con rigidez `k = (2π/response)²` y
//! amortiguamiento `c = 2·ζ·√k`, integrado con Euler semi-implícito en
//! subpasos fijos para que sea estable aunque el frame tarde.

use std::f32::consts::TAU;

/// Paso máximo de integración. Con 1/240 s el muelle es estable incluso con
/// `response` muy cortos.
const MAX_SUBSTEP: f32 = 1.0 / 240.0;

/// Distancia y velocidad por debajo de las cuales el muelle se da por parado.
const REST_DISTANCE: f32 = 0.01;
const REST_VELOCITY: f32 = 0.05;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SpringParams {
    pub response: f32,
    pub damping_fraction: f32,
}

impl SpringParams {
    pub const fn new(response: f32, damping_fraction: f32) -> Self {
        Self {
            response,
            damping_fraction,
        }
    }

    fn stiffness(&self) -> f32 {
        let omega = TAU / self.response.max(1e-3);
        omega * omega
    }

    fn damping(&self) -> f32 {
        2.0 * self.damping_fraction * self.stiffness().sqrt()
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Spring {
    pub value: f32,
    pub velocity: f32,
    pub target: f32,
    pub params: SpringParams,
}

impl Spring {
    pub fn new(value: f32, params: SpringParams) -> Self {
        Self {
            value,
            velocity: 0.0,
            target: value,
            params,
        }
    }

    /// Cambia el destino conservando la velocidad actual, de modo que una
    /// animación interrumpida a medias continúa sin saltos.
    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    /// Cambia destino y curva a la vez (por ejemplo, más rebote al expandir
    /// que al contraer).
    pub fn animate_to(&mut self, target: f32, params: SpringParams) {
        self.target = target;
        self.params = params;
    }

    /// Da un impulso sin cambiar el destino (el bote de un icono al pulsarlo).
    pub fn kick(&mut self, velocity: f32) {
        self.velocity += velocity;
    }

    pub fn snap(&mut self, value: f32) {
        self.value = value;
        self.target = value;
        self.velocity = 0.0;
    }

    pub fn is_settled(&self) -> bool {
        (self.value - self.target).abs() < REST_DISTANCE && self.velocity.abs() < REST_VELOCITY
    }

    pub fn update(&mut self, dt: f32) {
        if dt <= 0.0 {
            return;
        }
        if self.is_settled() {
            self.value = self.target;
            self.velocity = 0.0;
            return;
        }
        let k = self.params.stiffness();
        let c = self.params.damping();
        let steps = (dt / MAX_SUBSTEP).ceil().max(1.0) as usize;
        let h = dt / steps as f32;
        for _ in 0..steps {
            let accel = -k * (self.value - self.target) - c * self.velocity;
            self.velocity += accel * h;
            self.value += self.velocity * h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(spring: &mut Spring, seconds: f32) -> (f32, f32) {
        // Devuelve (máximo alcanzado, mínimo alcanzado).
        let mut max = spring.value;
        let mut min = spring.value;
        let mut t = 0.0;
        while t < seconds {
            spring.update(1.0 / 60.0);
            max = max.max(spring.value);
            min = min.min(spring.value);
            t += 1.0 / 60.0;
        }
        (max, min)
    }

    #[test]
    fn converges_to_target() {
        let mut s = Spring::new(0.0, SpringParams::new(0.4, 0.7));
        s.set_target(100.0);
        run(&mut s, 3.0);
        assert!(s.is_settled());
        assert_eq!(s.value, 100.0);
    }

    #[test]
    fn underdamped_overshoots() {
        let mut s = Spring::new(0.0, SpringParams::new(0.4, 0.5));
        s.set_target(100.0);
        let (max, _) = run(&mut s, 2.0);
        assert!(max > 105.0, "max = {max}");
    }

    #[test]
    fn critically_damped_does_not_overshoot() {
        let mut s = Spring::new(0.0, SpringParams::new(0.4, 1.0));
        s.set_target(100.0);
        let (max, _) = run(&mut s, 2.0);
        assert!(max <= 100.0 + REST_DISTANCE, "max = {max}");
    }

    #[test]
    fn stable_with_long_frames() {
        // Un frame de 200 ms (ventana arrastrada, máquina cargada) no debe
        // hacer explotar la integración.
        let mut s = Spring::new(0.0, SpringParams::new(0.15, 0.6));
        s.set_target(1.0);
        for _ in 0..20 {
            s.update(0.2);
            assert!(s.value.is_finite() && s.value.abs() < 10.0);
        }
        assert!(s.is_settled());
    }

    #[test]
    fn retarget_keeps_velocity() {
        let mut s = Spring::new(0.0, SpringParams::new(0.4, 0.8));
        s.set_target(100.0);
        s.update(0.05);
        let v = s.velocity;
        s.set_target(0.0);
        assert_eq!(s.velocity, v);
    }
}
