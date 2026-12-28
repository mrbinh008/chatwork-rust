use iced::advanced::widget::{tree, Operation, Tree};
use iced::advanced::{layout, mouse, overlay, renderer, Clipboard, Layout, Shell, Widget};
use iced::widget::text_editor::Action;
use iced::{window, Element, Event, Length, Point, Rectangle, Renderer, Size, Theme};

use super::state::UiMessage;

/// Let the normal message handle clicks on links and files, then open the
/// read-only selection editor when the pointer begins a text drag.
pub(super) struct MessageSelection<'a> {
    content: Element<'a, UiMessage>,
    room_id: u64,
    message_id: &'a str,
    plain_text: Option<String>,
}

#[derive(Default)]
struct Drag {
    room_id: u64,
    message_id: String,
    anchor: Option<Point>,
    end: Option<Point>,
    pointer_origin: Point,
    started: bool,
}

impl<'a> MessageSelection<'a> {
    pub(super) fn wrap(
        content: Element<'a, UiMessage>,
        room_id: u64,
        message_id: &'a str,
        plain_text: Option<String>,
    ) -> Element<'a, UiMessage> {
        Element::new(Self {
            content,
            room_id,
            message_id,
            plain_text,
        })
    }
}

impl Widget<UiMessage, Theme, Renderer> for MessageSelection<'_> {
    fn tag(&self) -> tree::Tag {
        tree::Tag::of::<Drag>()
    }

    fn state(&self) -> tree::State {
        tree::State::new(Drag {
            room_id: self.room_id,
            message_id: self.message_id.to_owned(),
            ..Drag::default()
        })
    }

    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.content.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        let drag = tree.state.downcast_ref::<Drag>();
        if drag.room_id != self.room_id || drag.message_id != self.message_id {
            tree.state = self.state();
        }
        tree.diff_children(&[self.content.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.content.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        self.content
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits)
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.content
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
    }

    fn draw(
        &self,
        tree: &Tree,
        renderer: &mut Renderer,
        theme: &Theme,
        style: &renderer::Style,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
    ) {
        self.content.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
    }

    fn overlay<'a>(
        &'a mut self,
        tree: &'a mut Tree,
        layout: Layout<'a>,
        renderer: &Renderer,
        viewport: &Rectangle,
        translation: iced::Vector,
    ) -> Option<overlay::Element<'a, UiMessage, Theme, Renderer>> {
        self.content.as_widget_mut().overlay(
            &mut tree.children[0],
            layout,
            renderer,
            viewport,
            translation,
        )
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        let interaction = self.content.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        );
        if interaction == mouse::Interaction::None
            && self.plain_text.is_some()
            && cursor.is_over(layout.bounds())
            && cursor.is_over(*viewport)
        {
            mouse::Interaction::Text
        } else {
            interaction
        }
    }

    fn update(
        &mut self,
        tree: &mut Tree,
        event: &Event,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        renderer: &Renderer,
        clipboard: &mut dyn Clipboard,
        shell: &mut Shell<'_, UiMessage>,
        viewport: &Rectangle,
    ) {
        let drag = tree.state.downcast_mut::<Drag>();
        let bounds = layout.bounds();
        if self.plain_text.is_none() {
            // The editor has now been laid out and can resolve mouse coordinates.
            if let Some(end) = drag.end.take() {
                if let Some(anchor) = drag.anchor.take() {
                    shell.publish(UiMessage::MessageTextSelectAction(Action::Click(anchor)));
                }
                shell.publish(UiMessage::MessageTextSelectAction(Action::Drag(end)));
            }
            if drag.started {
                match event {
                    Event::Mouse(mouse::Event::CursorMoved { position }) => {
                        let end = *position - (drag.pointer_origin - Point::ORIGIN);
                        shell.publish(UiMessage::MessageTextSelectAction(Action::Drag(end)));
                        return;
                    }
                    Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
                    | Event::Window(window::Event::Unfocused) => drag.started = false,
                    _ => {}
                }
            }
        }

        self.content.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        let Some(text) = &self.plain_text else {
            return;
        };
        let start_selection = || UiMessage::StartMessageTextSelect {
            room_id: self.room_id,
            message_id: self.message_id.to_owned(),
            text: text.clone(),
        };

        match event {
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                drag.started = false;
                drag.end = None;
                drag.anchor = if !shell.is_event_captured() && cursor.is_over(*viewport) {
                    cursor.position_in(bounds)
                } else {
                    None
                };
            }
            Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Right))
                if cursor.is_over(bounds) && cursor.is_over(*viewport) =>
            {
                shell.publish(start_selection());
                shell.capture_event();
            }
            Event::Mouse(mouse::Event::CursorMoved { position }) => {
                if drag.started {
                    drag.end = Some(*position - (drag.pointer_origin - Point::ORIGIN));
                } else if let (Some(anchor), Some(point)) = (drag.anchor, cursor.position()) {
                    let end = point - (bounds.position() - Point::ORIGIN);
                    if anchor.distance(end) >= 3.0 {
                        drag.end = Some(end);
                        drag.pointer_origin = *position - (end - Point::ORIGIN);
                        drag.started = true;
                        shell.publish(start_selection());
                        shell.capture_event();
                    }
                }
            }
            Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
            | Event::Window(window::Event::Unfocused) => {
                drag.started = false;
                if drag.end.is_none() {
                    drag.anchor = None;
                }
            }
            _ => {}
        }
    }
}
