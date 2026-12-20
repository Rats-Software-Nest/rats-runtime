//! Camadas RGBA compostas por backends com acesso a pixels.
//!
//! A aplicação descreve onde a imagem fica em coordenadas de células e como ela
//! ocupa esse espaço. O backend informa o tamanho da célula em pixels com
//! [`PixelMetrics`] e usa [`RasterLayer::project`] para obter o retângulo
//! visível na superfície e a região correspondente da textura.

use ratatui::layout::Rect;
use std::sync::Arc;

/// Como a imagem ocupa a sua [`Placement`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Fit {
    /// Estica a imagem até preencher a área, sem preservar a proporção.
    #[default]
    Fill,
    /// Reduz ou amplia preservando a proporção, com a imagem inteira visível e
    /// centralizada. Sobra margem transparente em um dos eixos.
    Contain,
    /// Preserva a proporção e cobre a área inteira, centralizada. O excesso fica
    /// fora do recorte.
    Cover,
}

/// Posição da imagem em células, que pode começar fora da tela.
///
/// Documentos roláveis usam coordenadas negativas para imagens que começam
/// acima ou à esquerda da área visível.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: u16,
    pub height: u16,
}

impl Placement {
    /// Parte da posição que cai dentro de `viewport`, ou `None` se não houver.
    pub fn visible(&self, viewport: Rect) -> Option<Rect> {
        let left = i64::from(self.x).max(i64::from(viewport.x));
        let top = i64::from(self.y).max(i64::from(viewport.y));
        let right = (i64::from(self.x) + i64::from(self.width))
            .min(i64::from(viewport.x) + i64::from(viewport.width));
        let bottom = (i64::from(self.y) + i64::from(self.height))
            .min(i64::from(viewport.y) + i64::from(viewport.height));
        (left < right && top < bottom).then(|| {
            // Os limites vêm do viewport, então cabem em u16.
            Rect::new(
                left as u16,
                top as u16,
                (right - left) as u16,
                (bottom - top) as u16,
            )
        })
    }
}

impl From<Rect> for Placement {
    fn from(area: Rect) -> Self {
        Self {
            x: i32::from(area.x),
            y: i32::from(area.y),
            width: area.width,
            height: area.height,
        }
    }
}

/// Tamanho da célula em pixels físicos e fator de escala da janela.
///
/// O backend informa os valores com [`crate::Runtime::set_pixel_metrics`]. A
/// aplicação os usa para rasterizar SVG, fórmulas e diagramas na resolução
/// final, sem reamostragem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelMetrics {
    /// Largura de uma célula em pixels físicos.
    pub cell_width: u32,
    /// Altura de uma célula em pixels físicos.
    pub cell_height: u32,
    /// Pixels físicos por pixel lógico (1.0 sem HiDPI).
    pub scale_factor: f64,
}

impl PixelMetrics {
    /// Tamanho em pixels físicos de uma área de `columns` por `rows` células.
    pub fn pixels(&self, columns: u16, rows: u16) -> (u32, u32) {
        (
            self.cell_width.saturating_mul(u32::from(columns)),
            self.cell_height.saturating_mul(u32::from(rows)),
        )
    }
}

/// Retângulo em pixels, ou em coordenadas normalizadas de textura.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PixelRect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl PixelRect {
    fn right(&self) -> f64 {
        self.x + self.width
    }

    fn bottom(&self) -> f64 {
        self.y + self.height
    }

    fn intersect(&self, other: &Self) -> Option<Self> {
        let x = self.x.max(other.x);
        let y = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        (x < right && y < bottom).then_some(Self {
            x,
            y,
            width: right - x,
            height: bottom - y,
        })
    }
}

/// Resultado de [`RasterLayer::project`]: onde desenhar e qual parte da imagem.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Projection {
    /// Retângulo visível na superfície, em pixels físicos.
    pub destination: PixelRect,
    /// Região correspondente da imagem, em coordenadas de textura de 0 a 1.
    pub source: PixelRect,
}

/// Uma imagem RGBA em coordenadas de células, por cima da interface Ratatui.
///
/// `area` é o recorte visível. Por padrão a imagem ocupa a própria `area` com
/// [`Fit::Fill`]; [`RasterLayer::with_placement`] e [`RasterLayer::with_fit`]
/// mudam isso.
#[derive(Clone, Debug)]
pub struct RasterLayer {
    pub area: Rect,
    placement: Placement,
    fit: Fit,
    width: u32,
    height: u32,
    rgba: Arc<[u8]>,
}

impl RasterLayer {
    /// Cria uma camada com pixels RGBA8 em ordem de linhas.
    ///
    /// Retorna `None` se a área estiver vazia, se a imagem não tiver pixels ou se
    /// `rgba` não tiver exatamente `width * height * 4` bytes.
    pub fn new(area: Rect, width: u32, height: u32, rgba: Arc<[u8]>) -> Option<Self> {
        let size = (width as usize)
            .checked_mul(height as usize)?
            .checked_mul(4)?;
        if area.is_empty() || size == 0 || rgba.len() != size {
            return None;
        }
        Some(Self {
            area,
            placement: area.into(),
            fit: Fit::Fill,
            width,
            height,
            rgba,
        })
    }

    /// Posiciona a imagem em `placement` e reduz o recorte à parte visível.
    ///
    /// O recorte atual funciona como viewport. Retorna `None` se nada da
    /// imagem ficar visível ou se a posição não tiver tamanho.
    pub fn with_placement(mut self, placement: Placement) -> Option<Self> {
        if placement.width == 0 || placement.height == 0 {
            return None;
        }
        self.area = placement.visible(self.area)?;
        self.placement = placement;
        Some(self)
    }

    /// Define como a imagem ocupa a sua posição.
    pub fn with_fit(mut self, fit: Fit) -> Self {
        self.fit = fit;
        self
    }

    /// Posição completa da imagem, possivelmente maior que o recorte.
    pub fn placement(&self) -> Placement {
        self.placement
    }

    /// Modo de ajuste da imagem.
    pub fn fit(&self) -> Fit {
        self.fit
    }

    /// Largura e altura da imagem em pixels.
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }

    /// Pixels RGBA8 compartilhados.
    pub fn rgba(&self) -> &Arc<[u8]> {
        &self.rgba
    }

    /// Indica se as duas camadas usam o mesmo buffer de pixels.
    ///
    /// Backends usam isto para reaproveitar texturas já enviadas à GPU.
    pub fn shares_pixels(&self, other: &Self) -> bool {
        self.dimensions() == other.dimensions() && Arc::ptr_eq(&self.rgba, &other.rgba)
    }

    /// Indica se as duas camadas desenham o mesmo resultado.
    pub fn same_layout(&self, other: &Self) -> bool {
        self.area == other.area
            && self.placement == other.placement
            && self.fit == other.fit
            && self.shares_pixels(other)
    }

    /// Calcula o retângulo visível em uma superfície de `surface` pixels com
    /// células de `cell` pixels, já aplicando ajuste e recorte.
    ///
    /// Retorna `None` quando nada fica visível ou as métricas são nulas.
    pub fn project(&self, cell: (u32, u32), surface: (u32, u32)) -> Option<Projection> {
        if cell.0 == 0 || cell.1 == 0 {
            return None;
        }
        let (cw, ch) = (f64::from(cell.0), f64::from(cell.1));
        let frame = PixelRect {
            x: f64::from(self.placement.x) * cw,
            y: f64::from(self.placement.y) * ch,
            width: f64::from(self.placement.width) * cw,
            height: f64::from(self.placement.height) * ch,
        };
        let image = fit(self.fit, (self.width, self.height), frame);
        let clip = PixelRect {
            x: f64::from(self.area.x) * cw,
            y: f64::from(self.area.y) * ch,
            width: f64::from(self.area.width) * cw,
            height: f64::from(self.area.height) * ch,
        }
        .intersect(&PixelRect {
            x: 0.0,
            y: 0.0,
            width: f64::from(surface.0),
            height: f64::from(surface.1),
        })?;
        let destination = image.intersect(&clip)?;
        let source = PixelRect {
            x: (destination.x - image.x) / image.width,
            y: (destination.y - image.y) / image.height,
            width: destination.width / image.width,
            height: destination.height / image.height,
        };
        Some(Projection {
            destination,
            source,
        })
    }
}

fn fit(fit: Fit, (width, height): (u32, u32), frame: PixelRect) -> PixelRect {
    let (width, height) = (f64::from(width), f64::from(height));
    let scale = match fit {
        Fit::Fill => return frame,
        Fit::Contain => (frame.width / width).min(frame.height / height),
        Fit::Cover => (frame.width / width).max(frame.height / height),
    };
    let (w, h) = (width * scale, height * scale);
    PixelRect {
        x: frame.x + (frame.width - w) / 2.0,
        y: frame.y + (frame.height - h) / 2.0,
        width: w,
        height: h,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn layer(area: Rect, width: u32, height: u32) -> RasterLayer {
        let size = (width * height * 4) as usize;
        RasterLayer::new(area, width, height, Arc::from(vec![0; size])).unwrap()
    }

    fn rect(x: f64, y: f64, width: f64, height: f64) -> PixelRect {
        PixelRect {
            x,
            y,
            width,
            height,
        }
    }

    #[test]
    fn fill_covers_the_cells() {
        let projection = layer(Rect::new(1, 2, 3, 4), 10, 10)
            .project((8, 16), (800, 600))
            .unwrap();
        assert_eq!(projection.destination, rect(8.0, 32.0, 24.0, 64.0));
        assert_eq!(projection.source, rect(0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn contain_centers_with_margins() {
        // 10 células de 8x16 = 80x160 px; imagem quadrada vira 80x80 centrada.
        let projection = layer(Rect::new(0, 0, 10, 10), 4, 4)
            .with_fit(Fit::Contain)
            .project((8, 16), (800, 600))
            .unwrap();
        assert_eq!(projection.destination, rect(0.0, 40.0, 80.0, 80.0));
        assert_eq!(projection.source, rect(0.0, 0.0, 1.0, 1.0));
    }

    #[test]
    fn cover_crops_the_excess() {
        let projection = layer(Rect::new(0, 0, 10, 10), 4, 4)
            .with_fit(Fit::Cover)
            .project((8, 16), (800, 600))
            .unwrap();
        assert_eq!(projection.destination, rect(0.0, 0.0, 80.0, 160.0));
        assert_eq!(projection.source, rect(0.25, 0.0, 0.5, 1.0));
    }

    #[test]
    fn placement_above_the_viewport_shows_the_bottom() {
        let viewport = Rect::new(0, 0, 20, 10);
        let layer = layer(viewport, 10, 10)
            .with_placement(Placement {
                x: 0,
                y: -2,
                width: 4,
                height: 4,
            })
            .unwrap();
        assert_eq!(layer.area, Rect::new(0, 0, 4, 2));
        let projection = layer.project((10, 10), (200, 100)).unwrap();
        assert_eq!(projection.destination, rect(0.0, 0.0, 40.0, 20.0));
        assert_eq!(projection.source, rect(0.0, 0.5, 1.0, 0.5));
    }

    #[test]
    fn placement_outside_the_viewport_is_dropped() {
        let viewport = Rect::new(0, 0, 20, 10);
        let outside = Placement {
            x: 0,
            y: -4,
            width: 4,
            height: 4,
        };
        assert!(layer(viewport, 1, 1).with_placement(outside).is_none());
        let empty = Placement {
            width: 0,
            ..outside
        };
        assert!(layer(viewport, 1, 1).with_placement(empty).is_none());
    }

    #[test]
    fn surface_bounds_clip_the_projection() {
        let projection = layer(Rect::new(0, 0, 10, 10), 10, 10)
            .project((10, 10), (50, 100))
            .unwrap();
        assert_eq!(projection.destination, rect(0.0, 0.0, 50.0, 100.0));
        assert_eq!(projection.source, rect(0.0, 0.0, 0.5, 1.0));
        assert!(
            layer(Rect::new(10, 0, 2, 2), 1, 1)
                .project((10, 10), (50, 100))
                .is_none()
        );
        assert!(
            layer(Rect::new(0, 0, 2, 2), 1, 1)
                .project((0, 10), (50, 100))
                .is_none()
        );
    }

    #[test]
    fn layouts_compare_by_shared_pixels() {
        let a = layer(Rect::new(0, 0, 2, 2), 1, 1);
        let b = a.clone();
        assert!(a.same_layout(&b));
        assert!(!a.same_layout(&b.clone().with_fit(Fit::Cover)));
        assert!(!a.shares_pixels(&layer(Rect::new(0, 0, 2, 2), 1, 1)));
    }

    #[test]
    fn metrics_scale_cell_counts() {
        let metrics = PixelMetrics {
            cell_width: 9,
            cell_height: 18,
            scale_factor: 1.5,
        };
        assert_eq!(metrics.pixels(10, 2), (90, 36));
    }
}
