use super::*;
use iced::{
    Point as P, Rectangle, Renderer, mouse,
    widget::canvas::{self, Frame, Path, Stroke, gradient},
};

pub enum Art {
    Logo,
    Scene,
    Chart(Vec<[f32; 2]>),
    Nav(Page),
}
fn line(f: &mut Frame, points: &[(f32, f32)], color: Color, width: f32) {
    let path = Path::new(|b| {
        for (i, &(x, y)) in points.iter().enumerate() {
            if i == 0 {
                b.move_to(P::new(x, y))
            } else {
                b.line_to(P::new(x, y))
            }
        }
    });
    f.stroke(
        &path,
        Stroke::default()
            .with_color(color)
            .with_width(width)
            .with_line_cap(canvas::LineCap::Round)
            .with_line_join(canvas::LineJoin::Round),
    );
}
fn shape(f: &mut Frame, points: &[(f32, f32)], c: Color) {
    let path = Path::new(|b| {
        b.move_to(P::from(points[0]));
        for p in &points[1..] {
            b.line_to(P::from(*p));
        }
        b.close();
    });
    f.fill(&path, c);
}
fn landscape(f: &mut Frame) {
    let (w, h) = (f.width(), f.height());
    let sky = gradient::Linear::new(P::ORIGIN, P::new(w, h * 0.48))
        .add_stop(0., color!(0x152729))
        .add_stop(0.52, color!(0x17383b))
        .add_stop(1., color!(0x236260));
    f.fill(
        &Path::rounded_rectangle(P::ORIGIN, f.size(), 20.into()),
        sky,
    );
    let s = (w / 740.).min(1.25);
    let x = w * 0.79;
    let y = h * 0.73;
    for i in 0..50 {
        let p = P::new(
            w * (0.46 + 0.52 * ((i * 73 % 101) as f32 / 101.)),
            h * (0.07 + 0.5 * ((i * 19 % 61) as f32 / 61.)),
        );
        f.fill(
            &Path::circle(p, if i % 7 == 0 { 1.35 } else { 0.65 }),
            MINT.scale_alpha(0.65),
        );
    }
    let moon = P::new(x + 32. * s, y - 83. * s);
    for r in [75., 60., 46., 34.] {
        f.fill(
            &Path::circle(moon, r * s),
            if r == 34. {
                color!(0xffdda3)
            } else {
                color!(0xffdda3).scale_alpha(0.055)
            },
        );
    }
    for layer in 0..3 {
        let start = 0.36 + layer as f32 * 0.08;
        let mut points = vec![(w * start, y)];
        for i in 0..=100 {
            let t = i as f32 / 100.;
            let wave = (t * 8. + layer as f32 * 2.).sin() * 0.32 + (t * 16.).cos() * 0.11;
            let height = (1. - layer as f32 * 0.24 + wave) * s * 64. * (t * 3.).min(1.);
            points.push((w * (start + (1. - start) * t), y - height));
        }
        points.push((w, y));
        shape(
            f,
            &points,
            [color!(0x376f6d), color!(0x1d4b4d), color!(0x102c34)][layer],
        );
    }
    shape(
        f,
        &[
            (w * 0.38, y),
            (w * 0.63, y - 5.),
            (w * 0.81, y),
            (w, y - 8.),
            (w, y),
            (w * 0.45, y + 3.),
        ],
        color!(0x112f34),
    );
    for i in 0..48 {
        let dx = ((i * 43 % 97) as f32 / 97. - 0.5) * w * 0.41;
        let py = y + 5. + (i * 17 % 53) as f32 / 53. * (h - y - 12.);
        let c = if (dx - 32. * s).abs() < 27. * s {
            color!(0xffdda3)
        } else {
            MINT
        };
        line(
            f,
            &[(x + dx - 12. * s, py), (x + dx, py)],
            c.scale_alpha(0.36),
            1.5,
        );
    }
}
fn graph(f: &mut Frame, data: &[[f32; 2]]) {
    let (w, h) = (f.width(), f.height() - 4.);
    for i in 0..=4 {
        let y = 2. + h * i as f32 / 4.;
        line(f, &[(0., y), (w, y)], LINE, 1.);
    }
    let peak = data.iter().flatten().copied().fold(0.01_f32, f32::max);
    for (k, c) in [MINT, BLUE].into_iter().enumerate() {
        let mut points: Vec<_> = data
            .iter()
            .enumerate()
            .map(|(i, d)| {
                let x = (60 - data.len() + i) as f32 * w / (60 - 1) as f32;
                (x, 2. + h * (1. - d[k] / peak))
            })
            .collect();
        if let Some(&(x, y)) = points.last() {
            f.fill(&Path::circle(P::new(x - 2., y), 3.), c);
            line(f, &points, c, 2.);
            points.extend([(w, h + 2.), (points[0].0, h + 2.)]);
            shape(f, &points, c.scale_alpha(0.09));
        }
    }
}
impl canvas::Program<Msg> for Art {
    type State = ();
    fn draw(
        &self,
        _: &(),
        renderer: &Renderer,
        _: &Theme,
        bounds: Rectangle,
        _: mouse::Cursor,
    ) -> Vec<canvas::Geometry> {
        let mut f = Frame::new(renderer, bounds.size());
        match self {
            Self::Scene => landscape(&mut f),
            Self::Chart(data) => graph(&mut f, data),
            Self::Logo => {
                for y in [10., 17., 24.] {
                    let p = Path::new(|b| {
                        b.move_to(P::new(2., y));
                        b.bezier_curve_to(
                            P::new(13., y - 13.),
                            P::new(21., y + 13.),
                            P::new(32., y - 2.),
                        );
                    });
                    f.stroke(
                        &p,
                        Stroke::default()
                            .with_color(MINT)
                            .with_width(4.)
                            .with_line_cap(canvas::LineCap::Round),
                    );
                }
            }
            Self::Nav(page) => match page {
                Page::Home => line(
                    &mut f,
                    &[
                        (2., 9.),
                        (10., 2.),
                        (18., 9.),
                        (18., 18.),
                        (12., 18.),
                        (12., 12.),
                        (8., 12.),
                        (8., 18.),
                        (2., 18.),
                        (2., 9.),
                    ],
                    FG,
                    1.6,
                ),
                Page::Stats => {
                    for (x, y) in [(4., 11.), (10., 3.), (16., 7.)] {
                        line(&mut f, &[(x, 17.), (x, y)], FG, 2.4);
                    }
                }
                Page::Settings => {
                    for (x, y) in [(6., 5.), (14., 10.), (8., 15.)] {
                        line(&mut f, &[(2., y), (18., y)], FG, 1.5);
                        f.fill(&Path::circle(P::new(x, y), 2.3), FG);
                    }
                }
            },
        }
        vec![f.into_geometry()]
    }
}
