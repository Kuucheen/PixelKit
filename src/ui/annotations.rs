//! Shapes drawn on top of a capture. They are kept in source pixels, so they
//! stay on the content they were drawn on while the view zooms and moves.

use super::zoom_camera::ViewMapping;
use eframe::egui::{Color32, CornerRadius, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2};

/// Freehand points closer together than this, in screen points, add nothing.
const MIN_POINT_DISTANCE: f32 = 1.0;
/// An arrow or rectangle smaller than this, in screen points, was a stray click.
const MIN_SHAPE_SIZE: f32 = 4.0;
const ARROW_HEAD_LENGTH: f32 = 4.5;
const ARROW_HEAD_HALF_WIDTH: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AnnotationKind {
    Freehand,
    Arrow,
    Rectangle,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Annotation {
    kind: AnnotationKind,
    color: Color32,
    /// In source pixels, like the points.
    width: f32,
    /// Every point of a freehand line, otherwise the start and the end.
    points: Vec<Pos2>,
}

impl Annotation {
    /// Starts a shape at screen position `start`, `width` screen points thick.
    pub(super) fn new(
        kind: AnnotationKind,
        color: Color32,
        width: f32,
        start: Pos2,
        mapping: ViewMapping,
    ) -> Self {
        Self {
            kind,
            color,
            width: width / mapping.points_per_pixel(),
            points: vec![mapping.to_source(start)],
        }
    }

    pub(super) fn extend(&mut self, position: Pos2, mapping: ViewMapping) {
        let point = mapping.to_source(position);
        if self.kind != AnnotationKind::Freehand {
            self.points.truncate(1);
            self.points.push(point);
        } else if self.points.last().is_none_or(|last| {
            last.distance(point) * mapping.points_per_pixel() >= MIN_POINT_DISTANCE
        }) {
            self.points.push(point);
        }
    }

    #[cfg(test)]
    pub(super) fn points(&self) -> &[Pos2] {
        &self.points
    }

    fn is_stray_click(&self, mapping: ViewMapping) -> bool {
        self.kind != AnnotationKind::Freehand
            && self.points[0].distance(self.points[self.points.len() - 1])
                * mapping.points_per_pixel()
                < MIN_SHAPE_SIZE
    }

    pub(super) fn paint(&self, painter: &Painter, mapping: ViewMapping) {
        let width = (self.width * mapping.points_per_pixel()).max(1.0);
        let stroke = Stroke::new(width, self.color);
        let points: Vec<Pos2> = self
            .points
            .iter()
            .map(|point| mapping.to_screen(*point))
            .collect();
        let (start, end) = (points[0], points[points.len() - 1]);
        match self.kind {
            AnnotationKind::Freehand => {
                for joint in round_joints(&points) {
                    painter.circle_filled(joint, width * 0.5, self.color);
                }
                if points.len() > 1 {
                    painter.add(Shape::line(points, stroke));
                }
            }
            AnnotationKind::Arrow => {
                if let Some([tip, left, right, neck]) = arrow_head(start, end, width) {
                    painter.circle_filled(start, width * 0.5, self.color);
                    painter.line_segment([start, neck], stroke);
                    painter.add(Shape::convex_polygon(
                        vec![tip, left, right],
                        self.color,
                        Stroke::NONE,
                    ));
                }
            }
            AnnotationKind::Rectangle => {
                painter.rect_stroke(
                    Rect::from_two_pos(start, end),
                    CornerRadius::ZERO,
                    stroke,
                    StrokeKind::Middle,
                );
            }
        }
    }
}

/// egui draws lines without round caps and cuts sharp corners. Both ends and
/// every noticeable bend get a disc as wide as the line.
fn round_joints(points: &[Pos2]) -> impl Iterator<Item = Pos2> {
    let bends = points.windows(3).filter_map(|window| {
        let before = (window[1] - window[0]).normalized();
        let after = (window[2] - window[1]).normalized();
        (before.dot(after) < 0.97).then_some(window[1])
    });
    let ends = [points.first().copied(), points.last().copied()];
    ends.into_iter().flatten().chain(bends)
}

/// Tip, both corners, and the end of the shaft, which reaches slightly into
/// the head so no gap shows between them.
fn arrow_head(start: Pos2, end: Pos2, width: f32) -> Option<[Pos2; 4]> {
    let length = start.distance(end);
    if length <= f32::EPSILON {
        return None;
    }
    let direction = (end - start) / length;
    let head = (width * ARROW_HEAD_LENGTH).min(length);
    let half_width = head / ARROW_HEAD_LENGTH * ARROW_HEAD_HALF_WIDTH;
    let base = end - direction * head;
    let side = Vec2::new(-direction.y, direction.x) * half_width;
    Some([end, base + side, base - side, base + direction * head * 0.1])
}

#[derive(Debug)]
enum Edit {
    Add,
    Clear(Vec<Annotation>),
}

/// The finished annotations and how to undo them.
#[derive(Debug, Default)]
pub(super) struct Drawing {
    annotations: Vec<Annotation>,
    edits: Vec<Edit>,
}

impl Drawing {
    pub(super) fn add(&mut self, annotation: Annotation, mapping: ViewMapping) {
        if !annotation.is_stray_click(mapping) {
            self.annotations.push(annotation);
            self.edits.push(Edit::Add);
        }
    }

    pub(super) fn clear(&mut self) {
        if !self.is_empty() {
            self.edits
                .push(Edit::Clear(std::mem::take(&mut self.annotations)));
        }
    }

    pub(super) fn undo(&mut self) {
        match self.edits.pop() {
            Some(Edit::Add) => {
                self.annotations.pop();
            }
            Some(Edit::Clear(annotations)) => self.annotations = annotations,
            None => {}
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.annotations.is_empty()
    }

    pub(super) fn can_undo(&self) -> bool {
        !self.edits.is_empty()
    }

    pub(super) fn paint(&self, painter: &Painter, mapping: ViewMapping) {
        for annotation in &self.annotations {
            annotation.paint(painter, mapping);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{pos2, vec2};

    fn mapping(factor: f32) -> ViewMapping {
        ViewMapping {
            image_rect: Rect::from_min_size(Pos2::ZERO, vec2(1000.0, 500.0)),
            visible: Rect::from_min_size(pos2(200.0, 100.0), vec2(1000.0, 500.0) / factor),
        }
    }

    fn drawn(kind: AnnotationKind, path: &[Pos2], mapping: ViewMapping) -> Annotation {
        let mut annotation = Annotation::new(kind, Color32::RED, 6.0, path[0], mapping);
        for position in &path[1..] {
            annotation.extend(*position, mapping);
        }
        annotation
    }

    #[test]
    fn annotations_are_stored_in_source_pixels() {
        let line = drawn(
            AnnotationKind::Freehand,
            &[pos2(0.0, 0.0), pos2(0.4, 0.0), pos2(40.0, 20.0)],
            mapping(4.0),
        );
        assert_eq!(line.points, [pos2(200.0, 100.0), pos2(210.0, 105.0)]);
        assert_eq!(line.width, 1.5);
    }

    #[test]
    fn shapes_follow_the_pointer_with_two_points() {
        let shape = drawn(
            AnnotationKind::Rectangle,
            &[pos2(0.0, 0.0), pos2(300.0, 300.0), pos2(100.0, 50.0)],
            mapping(1.0),
        );
        assert_eq!(shape.points, [pos2(200.0, 100.0), pos2(300.0, 150.0)]);
    }

    #[test]
    fn a_tap_draws_a_dot_but_no_empty_shape() {
        let mut drawing = Drawing::default();
        for kind in [AnnotationKind::Arrow, AnnotationKind::Rectangle] {
            let click = [pos2(5.0, 5.0), pos2(6.0, 6.0)];
            drawing.add(drawn(kind, &click, mapping(2.0)), mapping(2.0));
            drawing.add(drawn(kind, &click[..1], mapping(2.0)), mapping(2.0));
        }
        assert!(drawing.is_empty() && !drawing.can_undo());
        drawing.add(
            drawn(AnnotationKind::Freehand, &[pos2(5.0, 5.0)], mapping(2.0)),
            mapping(2.0),
        );
        assert!(!drawing.is_empty());
    }

    #[test]
    fn undo_steps_back_through_additions_and_clears() {
        let view = mapping(1.0);
        let line = |x| {
            drawn(
                AnnotationKind::Arrow,
                &[pos2(x, 0.0), pos2(x, 90.0)],
                mapping(1.0),
            )
        };
        let mut drawing = Drawing::default();
        drawing.add(line(1.0), view);
        drawing.add(line(2.0), view);
        drawing.clear();
        drawing.clear();
        drawing.add(line(3.0), view);
        drawing.undo();
        assert!(drawing.is_empty());
        drawing.undo();
        assert_eq!(drawing.annotations, [line(1.0), line(2.0)]);
        drawing.undo();
        assert_eq!(drawing.annotations, [line(1.0)]);
        drawing.undo();
        drawing.undo();
        assert!(drawing.is_empty() && !drawing.can_undo());
    }

    #[test]
    fn arrow_head_points_at_the_end_and_shrinks_with_short_arrows() {
        let [tip, left, right, neck] = arrow_head(pos2(0.0, 0.0), pos2(100.0, 0.0), 4.0).unwrap();
        assert_eq!(tip, pos2(100.0, 0.0));
        assert_eq!((left.x, right.x), (82.0, 82.0));
        assert_eq!((left.y, right.y), (8.0, -8.0));
        assert!(neck.x > left.x && neck.x < tip.x);

        let [_, left, ..] = arrow_head(pos2(0.0, 0.0), pos2(9.0, 0.0), 4.0).unwrap();
        assert_eq!(left.x, 0.0);
        assert!(arrow_head(pos2(3.0, 3.0), pos2(3.0, 3.0), 4.0).is_none());
    }

    #[test]
    fn only_ends_and_real_bends_get_a_round_joint() {
        let points = [
            pos2(0.0, 0.0),
            pos2(10.0, 0.0),
            pos2(20.0, 1.0),
            pos2(20.0, 30.0),
        ];
        let joints: Vec<_> = round_joints(&points).collect();
        assert_eq!(joints, [points[0], points[3], points[2]]);
    }
}
