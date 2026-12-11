//! Aumento por proximidad al estilo del Dock de macOS.
//!
//! El Dock no amplía solo el icono bajo el cursor: cada icono crece según su
//! distancia al puntero con una caída suave (campana), y los vecinos se
//! apartan para hacerle sitio. Aquí se usa la caída `cos²`, que llega a 0 en
//! `range` con pendiente nula en los dos extremos, así no hay "escalones"
//! cuando un icono entra o sale de la zona de influencia.
//!
//! Igual que en el Dock, la escala se calcula con la posición **en reposo**
//! de cada icono, no con la posición ya desplazada. Si se usara la desplazada
//! el resultado realimentaría la entrada y los iconos temblarían.

use std::f32::consts::FRAC_PI_2;

/// Caída en campana: 1 cuando `distance` es 0, 0 a partir de `range`.
pub fn falloff(distance: f32, range: f32) -> f32 {
    if range <= 0.0 {
        return 0.0;
    }
    let t = distance.abs() / range;
    if t >= 1.0 {
        return 0.0;
    }
    let c = (t * FRAC_PI_2).cos();
    c * c
}

/// Proximidad de un punto a un rectángulo (x, y, w, h): 1 dentro, decae con
/// la distancia al borde y es 0 a partir de `range`.
pub fn proximity(px: f32, py: f32, rect: (f32, f32, f32, f32), range: f32) -> f32 {
    let (x, y, w, h) = rect;
    let dx = (x - px).max(0.0).max(px - (x + w));
    let dy = (y - py).max(0.0).max(py - (y + h));
    falloff((dx * dx + dy * dy).sqrt(), range)
}

/// Coloca `count` elementos de tamaño `base` separados por `gap`, centrados
/// en `center_x`, aplicando el aumento del Dock respecto a `cursor_x`.
///
/// `amount` (0..1) atenúa el efecto entero: permite que el aumento entre y
/// salga con un muelle cuando el cursor entra o sale de la fila.
///
/// Devuelve, por elemento, `(centro_x, escala)`.
#[allow(clippy::too_many_arguments)]
pub fn dock_layout(
    count: usize,
    base: f32,
    gap: f32,
    center_x: f32,
    cursor_x: Option<f32>,
    max_scale: f32,
    range: f32,
    amount: f32,
) -> Vec<(f32, f32)> {
    if count == 0 {
        return Vec::new();
    }
    let rest_width = count as f32 * base + (count - 1) as f32 * gap;
    let rest_left = center_x - rest_width / 2.0;

    let scales: Vec<f32> = (0..count)
        .map(|i| {
            let rest_center = rest_left + base / 2.0 + i as f32 * (base + gap);
            let f = cursor_x.map_or(0.0, |cx| falloff(cx - rest_center, range));
            1.0 + (max_scale - 1.0) * f * amount.clamp(0.0, 1.0)
        })
        .collect();

    let width: f32 = scales.iter().map(|s| s * base).sum::<f32>() + (count - 1) as f32 * gap;
    let mut x = center_x - width / 2.0;
    scales
        .into_iter()
        .map(|s| {
            let w = s * base;
            let c = x + w / 2.0;
            x += w + gap;
            (c, s)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn falloff_shape() {
        assert_eq!(falloff(0.0, 100.0), 1.0);
        assert!(falloff(100.0, 100.0) < 1e-6);
        assert_eq!(falloff(250.0, 100.0), 0.0);
        assert!((falloff(30.0, 100.0) - falloff(-30.0, 100.0)).abs() < 1e-6);
        assert!(falloff(20.0, 100.0) > falloff(40.0, 100.0));
    }

    #[test]
    fn proximity_inside_and_outside() {
        let r = (100.0, 0.0, 200.0, 40.0);
        assert_eq!(proximity(150.0, 20.0, r, 80.0), 1.0);
        assert_eq!(proximity(150.0, 200.0, r, 80.0), 0.0);
        let near = proximity(150.0, 60.0, r, 80.0);
        assert!(near > 0.0 && near < 1.0);
    }

    #[test]
    fn hovered_item_is_largest() {
        let items = dock_layout(6, 40.0, 10.0, 300.0, Some(300.0 - 25.0), 1.8, 100.0, 1.0);
        let biggest = items
            .iter()
            .enumerate()
            .max_by(|a, b| a.1 .1.total_cmp(&b.1 .1))
            .unwrap()
            .0;
        assert_eq!(biggest, 2);
        assert!((items[2].1 - 1.8).abs() < 1e-4);
    }

    #[test]
    fn no_cursor_means_rest_layout() {
        let items = dock_layout(3, 40.0, 10.0, 0.0, None, 2.0, 100.0, 1.0);
        let xs: Vec<f32> = items.iter().map(|i| i.0).collect();
        assert_eq!(xs, vec![-50.0, 0.0, 50.0]);
        assert!(items.iter().all(|i| i.1 == 1.0));
    }

    #[test]
    fn neighbours_never_overlap() {
        for step in 0..=60 {
            let cx = -150.0 + step as f32 * 5.0;
            let items = dock_layout(6, 40.0, 10.0, 0.0, Some(cx), 1.8, 100.0, 1.0);
            for pair in items.windows(2) {
                let (c0, s0) = pair[0];
                let (c1, s1) = pair[1];
                let gap = (c1 - s1 * 20.0) - (c0 + s0 * 20.0);
                assert!((gap - 10.0).abs() < 1e-3);
            }
        }
    }
}
