//! Things at chosen places, all in one layer: the days and their events.

use iced::advanced::layout::{self, Layout};
use iced::advanced::widget::{Operation, Tree, Widget};
use iced::advanced::{Clipboard, Shell, mouse, overlay, renderer};
use iced::{Element, Event, Length, Point, Rectangle, Size, Vector};

pub struct Board<'a, Message> {
    width: Length,
    height: Length,
    places: Vec<Rectangle>,
    children: Vec<Element<'a, Message>>,
    on_press: Option<Box<dyn Fn(Point) -> Message + 'a>>,
}

impl<'a, Message> Board<'a, Message> {
    pub fn new(width: impl Into<Length>, height: impl Into<Length>) -> Self {
        Board { width: width.into(), height: height.into(), places: Vec::new(), children: Vec::new(), on_press: None }
    }

    /// Later ones are drawn over earlier ones, and get clicks first.
    pub fn put(&mut self, x: f32, y: f32, width: f32, height: f32, child: impl Into<Element<'a, Message>>) {
        self.places.push(Rectangle::new(Point::new(x, y), Size::new(width.max(0.0), height.max(0.0))));
        self.children.push(child.into());
    }

    /// A click that nothing on the board took.
    pub fn on_press(mut self, message: impl Fn(Point) -> Message + 'a) -> Self {
        self.on_press = Some(Box::new(message));
        self
    }
}

impl<Message> Widget<Message, iced::Theme, iced::Renderer> for Board<'_, Message> {
    fn children(&self) -> Vec<Tree> {
        self.children.iter().map(Tree::new).collect()
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&self.children);
    }

    fn size(&self) -> Size<Length> {
        Size::new(self.width, self.height)
    }

    fn layout(&mut self, tree: &mut Tree, renderer: &iced::Renderer, limits: &layout::Limits) -> layout::Node {
        let size = limits.resolve(self.width, self.height, Size::ZERO);
        let nodes = self
            .children
            .iter_mut()
            .zip(&mut tree.children)
            .zip(&self.places)
            .map(|((child, tree), place)| child.as_widget_mut().layout(tree, renderer, &layout::Limits::new(Size::ZERO, place.size())).move_to(place.position()))
            .collect();
        layout::Node::with_children(size, nodes)
    }

    fn operate(&mut self, tree: &mut Tree, layout: Layout<'_>, renderer: &iced::Renderer, operation: &mut dyn Operation) {
        operation.container(None, layout.bounds());
        operation.traverse(&mut |operation| {
            for ((child, tree), layout) in self.children.iter_mut().zip(&mut tree.children).zip(layout.children()) {
                child.as_widget_mut().operate(tree, layout, renderer, operation);
            }
        });
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &iced::Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, Message>,
        viewport: &Rectangle,
    ) {
        let parts: Vec<_> = self.children.iter_mut().zip(&mut tree.children).zip(layout.children()).collect();
        for ((child, tree), layout) in parts.into_iter().rev() {
            child.as_widget_mut().update(tree, event, layout, cursor, renderer, clipboard, shell, viewport);
            if shell.is_event_captured() {
                return;
            }
        }
        if let Some(on_press) = &self.on_press
            && matches!(event, Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)))
            && let Some(at) = cursor.position_in(layout.bounds())
        {
            shell.publish(on_press(at));
            shell.capture_event();
        }
    }

    fn mouse_interaction(&self, tree: &Tree, layout: Layout<'_>, cursor: mouse::Cursor, viewport: &Rectangle, renderer: &iced::Renderer) -> mouse::Interaction {
        self.children
            .iter()
            .zip(&tree.children)
            .zip(layout.children())
            .map(|((child, tree), layout)| child.as_widget().mouse_interaction(tree, layout, cursor, viewport, renderer))
            .max()
            .unwrap_or_default()
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut iced::Renderer,
        theme: &iced::Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        for ((child, tree), layout) in self.children.iter().zip(&tree.children).zip(layout.children()) {
            if let Some(seen) = layout.bounds().intersection(viewport) {
                child.as_widget().draw(tree, renderer, theme, style, layout, cursor, &seen);
            }
        }
    }

    fn overlay<'b>(
        &'b mut self,
        tree: &'b mut Tree,
        layout: Layout<'b>,
        renderer: &iced::Renderer,
        viewport: &Rectangle,
        translation: Vector,
    ) -> Option<overlay::Element<'b, Message, iced::Theme, iced::Renderer>> {
        overlay::from_children(&mut self.children, tree, layout, renderer, viewport, translation)
    }
}

impl<'a, Message: 'a> From<Board<'a, Message>> for Element<'a, Message> {
    fn from(board: Board<'a, Message>) -> Self {
        Element::new(board)
    }
}
