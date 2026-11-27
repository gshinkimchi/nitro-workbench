use std::{fmt::Write, fs, path::Path};

use roadrunner_nitro::rr::Matrix;

use crate::{
    engine::Run,
    visual::{self, Network},
};

#[derive(Clone, Copy)]
pub enum Format {
    Svg,
    Png,
}

struct Series<'a> {
    name: &'a str,
    segments: Vec<Vec<[f64; 2]>>,
    color: eframe::egui::Color32,
}

pub fn write(
    path: &Path,
    format: Format,
    title: &str,
    run: &Run,
    network: &Network,
) -> Result<(), String> {
    let svg = chart(title, &run.matrix, network, run.details.settling_time)?;
    match format {
        Format::Svg => fs::write(path, svg).map_err(|error| error.to_string()),
        Format::Png => {
            use resvg::{
                tiny_skia::{Pixmap, Transform},
                usvg::{Options, Tree},
            };
            let mut options = Options::default();
            options
                .fontdb_mut()
                .load_font_data(include_bytes!("../assets/Figtree-Variable.ttf").to_vec());
            let tree = Tree::from_str(&svg, &options).map_err(|error| error.to_string())?;
            let size = tree.size().to_int_size();
            let mut image = Pixmap::new(size.width() * 2, size.height() * 2)
                .ok_or("Could not allocate the plot image.")?;
            resvg::render(&tree, Transform::from_scale(2.0, 2.0), &mut image.as_mut());
            image.save_png(path).map_err(|error| error.to_string())
        }
    }
}

fn chart(
    title: &str,
    matrix: &Matrix,
    network: &Network,
    marker: Option<f64>,
) -> Result<String, String> {
    let (domain, domain_label) = visual::time_axis(matrix, network);
    let series = matrix
        .cols
        .iter()
        .enumerate()
        .filter(|(column, _)| Some(*column) != domain)
        .map(|(column, name)| Series {
            name,
            segments: visual::trace_segments(matrix, domain, column),
            color: visual::trace(network, column, name).color,
        })
        .collect::<Vec<_>>();
    let mut x = Limits::default();
    let mut y = Limits::default();
    for series in &series {
        for &[px, py] in series.segments.iter().flatten() {
            x.add(px);
            y.add(py);
        }
    }
    let (Some(x), Some(y)) = (x.complete(), y.complete()) else {
        return Err("The result has no finite samples to export.".into());
    };
    let width = 960;
    let plot = (78.0, 71.0, 850.0, 337.0);
    let projection = |[px, py]: [f64; 2]| {
        [
            plot.0 + plot.2 * x.normalize(px),
            plot.1 + plot.3 * (1.0 - y.normalize(py)),
        ]
    };
    let height = 475 + series.len().div_ceil(5) * 24;
    let escape = |s: &str| {
        s.replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
    };
    let title = escape(&title.chars().take(98).collect::<String>());
    let y_label = if series
        .iter()
        .all(|line| line.name.starts_with('[') && line.name.ends_with(']'))
    {
        "Concentration"
    } else {
        "Value"
    };
    let mut result = String::new();
    let _ = write!(
        result,
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}" font-family="Figtree, sans-serif"><title>{title}</title><rect width="{width}" height="{height}" fill="#ffffff"/><text x="34" y="40" font-size="22" fill="#1e2837">{title}</text><rect x="78" y="71" width="850" height="337" fill="#fafcfe" stroke="#d1dae5"/>"##
    );
    for i in 0..=5 {
        let x_ratio = f64::from(i) / 5.0;
        let value = x.evaluate(x_ratio);
        let px = plot.0 + plot.2 * x_ratio;
        let _ = write!(
            result,
            r##"<path d="M{px:.2} 71V408" stroke="#dce4ed" /><text x="{px:.2}" y="429" text-anchor="middle" font-size="13" fill="#536275">{value:.4e}</text>"##
        );
        let value = y.evaluate(x_ratio);
        let py = plot.1 + plot.3 * (1.0 - x_ratio);
        let _ = write!(
            result,
            r##"<path d="M78 {py:.2}H928" stroke="#dce4ed" /><text x="71" y="{:.2}" text-anchor="end" font-size="11" fill="#536275">{value:.3e}</text>"##,
            py + 3.8
        );
    }
    let _ = write!(
        result,
        r##"<text x="503" y="453" font-size="14" text-anchor="middle" fill="#536275">{}</text><text transform="translate(15 239) rotate(-90)" font-size="14" text-anchor="middle" fill="#536275">{y_label}</text>"##,
        escape(&domain_label)
    );
    if let Some(t) = marker.filter(|t| x.contains(*t)) {
        let px = plot.0 + plot.2 * x.normalize(t);
        let _ = write!(
            result,
            r##"<path d="M{px:.2} 71V408" stroke="#516370" stroke-width="1.4" stroke-dasharray="5 5"/><text x="{:.2}" y="63" fill="#516370" text-anchor="end" font-size="12">Settled at {t:.5}</text>"##,
            px - 5.0
        );
    }

    for (index, line) in series.iter().enumerate() {
        let [r, g, b, _] = line.color.to_array();
        let color = format!("#{r:02x}{g:02x}{b:02x}");
        let dash = visual::trace_dash(index).map_or(String::new(), |length| {
            format!(r#" stroke-dasharray="{length:.1} {length:.1}""#)
        });
        for segment in &line.segments {
            if segment.len() == 1 {
                let [a, b] = projection(segment[0]);
                let _ = write!(
                    result,
                    r#"<circle cx="{a:.2}" cy="{b:.2}" r="2.8" fill="{color}"/>"#
                );
                continue;
            }
            let _ = write!(
                result,
                r#"<path fill="none" stroke="{color}" stroke-width="2"{dash} d=""#
            );
            for (i, &point) in segment.iter().enumerate() {
                let [a, b] = projection(point);
                let _ = write!(result, "{}{a:.2} {b:.2}", if i == 0 { 'M' } else { 'L' });
            }
            result.push_str("\"/>");
        }
        let lx = 51 + (index % 5) * 181;
        let ly = 477 + (index / 5) * 24;
        let name = escape(&line.name.chars().take(21).collect::<String>());
        let _ = write!(
            result,
            r##"<path d="M{lx} {ly}h20" stroke="{color}" stroke-width="2"{dash}/><text x="{}" y="{}" font-size="13" fill="#1e2837">{name}</text>"##,
            lx + 27,
            ly + 4
        );
    }
    result.push_str("</svg>");
    Ok(result)
}

#[derive(Default)]
struct Limits(Option<(f64, f64)>);
impl Limits {
    fn add(&mut self, value: f64) {
        self.0 = Some(self.0.map_or((value, value), |(min, max)| {
            (min.min(value), max.max(value))
        }));
    }

    fn complete(self) -> Option<Self> {
        self.0.map(|(min, max)| {
            if min == max {
                let radius = max.abs().max(1.0) * 0.08;
                Self(Some((
                    (min - radius).max(-f64::MAX),
                    (max + radius).min(f64::MAX),
                )))
            } else {
                self
            }
        })
    }

    fn contains(&self, point: f64) -> bool {
        self.0
            .is_some_and(|(min, max)| min <= point && point <= max)
    }

    fn normalize(&self, value: f64) -> f64 {
        let (min, max) = self.0.unwrap_or((0.0, 1.0));
        let divisor = max.abs().max(min.abs());
        let span = max - min;
        if span.is_finite() {
            (value - min) / span
        } else {
            (value / divisor - min / divisor) / (max / divisor - min / divisor)
        }
    }

    fn evaluate(&self, t: f64) -> f64 {
        let (min, max) = self.0.unwrap_or((0.0, 1.0));
        min * (1.0 - t) + max * t
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vector_and_double_scale_png_render_actual_samples() {
        let network = Network::example().unwrap();
        let matrix = Matrix {
            nr: 3,
            nc: 2,
            cols: vec!["time".into(), "[S]".into()],
            rows: Vec::new(),
            data: vec![0.0, 1.0, 1.0, f64::NAN, 2.0, 0.25],
        };
        let run = Run {
            matrix,
            label: "Time course".into(),
            solver: "cvode".into(),
            elapsed: Default::default(),
            details: Default::default(),
        };
        let output = tempfile::tempdir().unwrap();
        let svg = output.path().join("plot.svg");
        let png = output.path().join("plot.png");
        write(&svg, Format::Svg, "S < I & P", &run, &network).unwrap();
        let svg = fs::read_to_string(svg).unwrap();
        assert!(svg.contains("S &lt; I &amp; P"));
        assert_eq!(svg.matches("<circle").count(), 2);
        assert!(roxmltree::Document::parse(&svg).is_ok());
        write(&png, Format::Png, "Simulation", &run, &network).unwrap();
        let png = fs::read(png).unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 1920);
    }
}
