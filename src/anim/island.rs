//! Máquina de estados de la isla.
//!
//! La isla vive anclada arriba al centro y tiene tres comportamientos:
//!
//! 1. **Reposo**: una píldora pequeña.
//! 2. **Hover**: al acercar el cursor crece un poco de forma continua según
//!    la proximidad, como un icono del Dock, sin cambiar de estado.
//! 3. **Expandida** (clic): se abre en un panel con rebote y muestra una fila
//!    de elementos que se amplían bajo el cursor con la curva del Dock. Un
//!    clic en un elemento lo hace botar; un clic fuera (o Esc) la cierra.
//!
//! Todas las magnitudes visibles son [`Spring`]s, así que cualquier cambio de
//! objetivo a mitad de animación continúa desde la velocidad actual.
//!
//! Las coordenadas son lógicas (puntos), con el origen arriba a la izquierda
//! de la pantalla o ventana que contiene la isla.

use super::magnify::{dock_layout, proximity};
use super::spring::{Spring, SpringParams};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }

    fn tuple(&self) -> (f32, f32, f32, f32) {
        (self.x, self.y, self.w, self.h)
    }
}

#[derive(Debug, Clone)]
pub struct IslandConfig {
    /// Separación entre el borde superior y la isla.
    pub top_margin: f32,
    pub collapsed_size: (f32, f32),
    pub expanded_size: (f32, f32),
    pub expanded_radius: f32,

    /// Crecimiento máximo en hover, como fracción del tamaño en reposo.
    pub hover_growth: (f32, f32),
    /// Distancia (desde el borde de la isla) a la que empieza a reaccionar.
    pub hover_range: f32,

    /// Fila de elementos dentro de la isla expandida.
    pub item_count: usize,
    pub item_size: f32,
    pub item_gap: f32,
    /// Distancia desde el borde superior de la isla a la fila.
    pub item_row_offset: f32,
    pub item_max_scale: f32,
    /// Alcance de la campana de aumento, en múltiplos de `item_size`.
    pub item_range_factor: f32,

    pub hover_spring: SpringParams,
    pub expand_spring: SpringParams,
    pub collapse_spring: SpringParams,
    pub magnify_spring: SpringParams,
    pub bounce_spring: SpringParams,
    /// Velocidad inicial del bote de un elemento al pulsarlo (pt/s).
    pub bounce_kick: f32,
}

impl Default for IslandConfig {
    fn default() -> Self {
        Self {
            top_margin: 8.0,
            collapsed_size: (180.0, 34.0),
            expanded_size: (440.0, 170.0),
            expanded_radius: 34.0,

            hover_growth: (0.22, 0.18),
            hover_range: 140.0,

            item_count: 6,
            item_size: 40.0,
            item_gap: 10.0,
            item_row_offset: 74.0,
            item_max_scale: 1.8,
            item_range_factor: 2.6,

            // Hover: responde rápido y casi sin rebote, como el Dock.
            hover_spring: SpringParams::new(0.22, 0.9),
            // Expandir: rebote visible. Contraer: más amortiguado para que
            // no "salte" al volver a la píldora.
            expand_spring: SpringParams::new(0.5, 0.68),
            collapse_spring: SpringParams::new(0.38, 0.88),
            magnify_spring: SpringParams::new(0.18, 1.0),
            bounce_spring: SpringParams::new(0.42, 0.28),
            bounce_kick: 300.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Collapsed,
    Expanded,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickOutcome {
    Expanded,
    Collapsed,
    ItemBounced(usize),
    Ignored,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ItemFrame {
    pub index: usize,
    pub rect: Rect,
    pub scale: f32,
}

/// Lo que hay que pintar en un instante dado.
#[derive(Debug, Clone, PartialEq)]
pub struct IslandFrame {
    pub rect: Rect,
    pub radius: f32,
    /// Opacidad del contenido de la isla expandida (0..1).
    pub content_alpha: f32,
    /// Progreso de la expansión (0 = píldora, 1 = panel). Puede pasar de 1
    /// durante el rebote.
    pub expansion: f32,
    pub items: Vec<ItemFrame>,
}

#[derive(Debug, Clone)]
pub struct Island {
    cfg: IslandConfig,
    mode: Mode,
    screen_width: f32,
    cursor: Option<(f32, f32)>,
    width: Spring,
    height: Spring,
    radius: Spring,
    magnify: Spring,
    bounces: Vec<Spring>,
}

impl Island {
    pub fn new(cfg: IslandConfig, screen_width: f32) -> Self {
        let (w, h) = cfg.collapsed_size;
        let bounces = vec![Spring::new(0.0, cfg.bounce_spring); cfg.item_count];
        Self {
            width: Spring::new(w, cfg.hover_spring),
            height: Spring::new(h, cfg.hover_spring),
            radius: Spring::new(h / 2.0, cfg.hover_spring),
            magnify: Spring::new(0.0, cfg.magnify_spring),
            bounces,
            mode: Mode::Collapsed,
            screen_width,
            cursor: None,
            cfg,
        }
    }

    pub fn config(&self) -> &IslandConfig {
        &self.cfg
    }

    pub fn mode(&self) -> Mode {
        self.mode
    }

    pub fn set_screen_width(&mut self, width: f32) {
        self.screen_width = width;
    }

    /// `None` cuando el cursor sale de la pantalla o ventana.
    pub fn pointer_moved(&mut self, cursor: Option<(f32, f32)>) {
        self.cursor = cursor;
    }

    /// Rectángulo de la isla en reposo. El hover se mide contra este y no
    /// contra el animado, para que crecer no "atraiga" más al cursor.
    pub fn resting_rect(&self) -> Rect {
        self.rect_for(self.cfg.collapsed_size)
    }

    fn rect_for(&self, (w, h): (f32, f32)) -> Rect {
        Rect {
            x: (self.screen_width - w) / 2.0,
            y: self.cfg.top_margin,
            w,
            h,
        }
    }

    pub fn current_rect(&self) -> Rect {
        self.rect_for((self.width.value.max(0.0), self.height.value.max(0.0)))
    }

    pub fn hover_amount(&self) -> f32 {
        match (self.mode, self.cursor) {
            (Mode::Collapsed, Some((x, y))) => {
                proximity(x, y, self.resting_rect().tuple(), self.cfg.hover_range)
            }
            _ => 0.0,
        }
    }

    pub fn click(&mut self, x: f32, y: f32) -> ClickOutcome {
        match self.mode {
            Mode::Collapsed => {
                // Se acepta el clic sobre la isla ya crecida por el hover.
                if self.current_rect().contains(x, y) || self.resting_rect().contains(x, y) {
                    self.expand();
                    ClickOutcome::Expanded
                } else {
                    ClickOutcome::Ignored
                }
            }
            Mode::Expanded => {
                if let Some(item) = self
                    .frame()
                    .items
                    .iter()
                    .find(|it| it.rect.contains(x, y))
                    .map(|it| it.index)
                {
                    self.bounces[item].kick(self.cfg.bounce_kick);
                    return ClickOutcome::ItemBounced(item);
                }
                self.collapse();
                ClickOutcome::Collapsed
            }
        }
    }

    pub fn expand(&mut self) {
        self.mode = Mode::Expanded;
        let p = self.cfg.expand_spring;
        let (w, h) = self.cfg.expanded_size;
        self.width.animate_to(w, p);
        self.height.animate_to(h, p);
        self.radius.animate_to(self.cfg.expanded_radius, p);
    }

    pub fn collapse(&mut self) {
        self.mode = Mode::Collapsed;
        // Los objetivos exactos (con el hover actual) se fijan en `update`.
        let p = self.cfg.collapse_spring;
        self.width.params = p;
        self.height.params = p;
        self.radius.params = p;
    }

    pub fn update(&mut self, dt: f32) {
        match self.mode {
            Mode::Collapsed => {
                let hover = self.hover_amount();
                let (w, h) = self.cfg.collapsed_size;
                let (gw, gh) = self.cfg.hover_growth;
                let tw = w * (1.0 + gw * hover);
                let th = h * (1.0 + gh * hover);
                // Al terminar de contraer se pasa a la curva de hover.
                if self.width.is_settled() && self.height.is_settled() {
                    self.width.params = self.cfg.hover_spring;
                    self.height.params = self.cfg.hover_spring;
                    self.radius.params = self.cfg.hover_spring;
                }
                self.width.set_target(tw);
                self.height.set_target(th);
                self.radius.set_target(th / 2.0);
                self.magnify.set_target(0.0);
            }
            Mode::Expanded => {
                let over_row = self.cursor.is_some_and(|(x, y)| {
                    let r = self.current_rect();
                    let row_y = r.y + self.cfg.item_row_offset;
                    let reach = self.cfg.item_size * self.cfg.item_max_scale;
                    r.contains(x, y) && y >= row_y - 0.5 * reach && y <= row_y + reach
                });
                self.magnify.set_target(if over_row { 1.0 } else { 0.0 });
            }
        }

        self.width.update(dt);
        self.height.update(dt);
        self.radius.update(dt);
        self.magnify.update(dt);
        for b in &mut self.bounces {
            b.update(dt);
        }
    }

    pub fn is_animating(&self) -> bool {
        !(self.width.is_settled()
            && self.height.is_settled()
            && self.radius.is_settled()
            && self.magnify.is_settled()
            && self.bounces.iter().all(Spring::is_settled))
    }

    pub fn frame(&self) -> IslandFrame {
        let rect = self.current_rect();
        let (cw, _) = self.cfg.collapsed_size;
        let (ew, _) = self.cfg.expanded_size;
        let expansion = (self.width.value - cw) / (ew - cw);

        // El contenido aparece en el último tramo de la expansión y se va en
        // cuanto la isla empieza a encoger, para no verse aplastado.
        let content_alpha = if self.mode == Mode::Expanded {
            ((expansion - 0.65) / 0.3).clamp(0.0, 1.0)
        } else {
            ((expansion - 0.8) / 0.2).clamp(0.0, 1.0)
        };

        let mut items = Vec::new();
        if content_alpha > 0.0 {
            let base = self.cfg.item_size;
            let center_x = rect.x + rect.w / 2.0;
            let layout = dock_layout(
                self.cfg.item_count,
                base,
                self.cfg.item_gap,
                center_x,
                self.cursor.map(|c| c.0),
                self.cfg.item_max_scale,
                base * self.cfg.item_range_factor,
                self.magnify.value,
            );
            let row_y = rect.y + self.cfg.item_row_offset;
            for (index, (cx, scale)) in layout.into_iter().enumerate() {
                let size = base * scale;
                // La isla cuelga del borde superior, así que los elementos
                // crecen hacia abajo (el Dock, que está abajo, crece hacia
                // arriba) y botan alejándose del borde.
                let y = row_y + self.bounces[index].value;
                items.push(ItemFrame {
                    index,
                    rect: Rect {
                        x: cx - size / 2.0,
                        y,
                        w: size,
                        h: size,
                    },
                    scale,
                });
            }
        }

        IslandFrame {
            rect,
            radius: self.radius.value.clamp(0.0, rect.h / 2.0),
            content_alpha,
            expansion,
            items,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DT: f32 = 1.0 / 120.0;
    const SCREEN: f32 = 1000.0;

    fn settle(island: &mut Island) {
        for _ in 0..(5.0 / DT) as usize {
            island.update(DT);
        }
        assert!(!island.is_animating());
    }

    #[test]
    fn starts_collapsed_and_centered() {
        let island = Island::new(IslandConfig::default(), SCREEN);
        let r = island.frame().rect;
        assert_eq!(island.mode(), Mode::Collapsed);
        assert_eq!(r.x + r.w / 2.0, SCREEN / 2.0);
        assert_eq!(r.y, 8.0);
        assert!(!island.is_animating());
    }

    #[test]
    fn hover_grows_with_proximity() {
        let mut island = Island::new(IslandConfig::default(), SCREEN);
        let w0 = island.frame().rect.w;

        island.pointer_moved(Some((500.0, 120.0)));
        settle(&mut island);
        let w_near = island.frame().rect.w;

        island.pointer_moved(Some((500.0, 20.0)));
        settle(&mut island);
        let w_over = island.frame().rect.w;

        assert!(w0 < w_near && w_near < w_over, "{w0} {w_near} {w_over}");
        assert!((w_over - 180.0 * 1.22).abs() < 0.1);
        assert_eq!(island.mode(), Mode::Collapsed);

        island.pointer_moved(None);
        settle(&mut island);
        assert_eq!(island.frame().rect.w, w0);
    }

    #[test]
    fn click_expands_with_overshoot_then_settles() {
        let cfg = IslandConfig::default();
        let mut island = Island::new(cfg.clone(), SCREEN);
        assert_eq!(island.click(500.0, 20.0), ClickOutcome::Expanded);

        let mut max_w: f32 = 0.0;
        for _ in 0..(3.0 / DT) as usize {
            island.update(DT);
            max_w = max_w.max(island.frame().rect.w);
        }
        assert!(max_w > cfg.expanded_size.0 + 5.0, "sin rebote: {max_w}");
        let f = island.frame();
        assert_eq!((f.rect.w, f.rect.h), cfg.expanded_size);
        assert_eq!(f.content_alpha, 1.0);
        assert_eq!(f.items.len(), cfg.item_count);
    }

    #[test]
    fn click_outside_collapses_and_item_click_bounces() {
        let mut island = Island::new(IslandConfig::default(), SCREEN);
        island.click(500.0, 20.0);
        settle(&mut island);

        let item = island.frame().items[3].rect;
        let (ix, iy) = (item.x + item.w / 2.0, item.y + item.h / 2.0);
        assert_eq!(island.click(ix, iy), ClickOutcome::ItemBounced(3));
        island.update(0.05);
        assert!(island.frame().items[3].rect.y > item.y);
        settle(&mut island);

        assert_eq!(island.click(50.0, 500.0), ClickOutcome::Collapsed);
        settle(&mut island);
        let f = island.frame();
        assert_eq!(f.rect.w, 180.0);
        assert!(f.items.is_empty());
    }

    #[test]
    fn row_magnifies_under_cursor() {
        let mut island = Island::new(IslandConfig::default(), SCREEN);
        island.click(500.0, 20.0);
        settle(&mut island);
        let target = island.frame().items[1].rect;
        island.pointer_moved(Some((target.x + target.w / 2.0, target.y + 10.0)));
        settle(&mut island);
        let items = island.frame().items;
        let biggest = items
            .iter()
            .max_by(|a, b| a.scale.total_cmp(&b.scale))
            .unwrap();
        assert_eq!(biggest.index, 1);
        assert!(biggest.scale > 1.7);
    }

    #[test]
    fn interrupting_expansion_reverses_smoothly() {
        let mut island = Island::new(IslandConfig::default(), SCREEN);
        island.click(500.0, 20.0);
        for _ in 0..10 {
            island.update(DT);
        }
        let before = island.frame().rect.w;
        island.collapse();
        island.update(DT);
        let after = island.frame().rect.w;
        // Sin saltos: el siguiente frame está cerca del anterior.
        assert!((after - before).abs() < 15.0, "{before} -> {after}");
    }
}
