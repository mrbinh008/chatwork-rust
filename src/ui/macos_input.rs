//! Supply the text context missing from Winit 0.30's AppKit text input client.
#![allow(unexpected_cfgs)] // objc 0.2 selectors reference its old cargo-clippy feature.
use std::cell::RefCell;
use std::collections::VecDeque;
use std::ops::Range;
use std::ptr;
use std::sync::Arc;

use iced::advanced::input_method;
use iced::advanced::text::highlighter::PlainText;
use iced::advanced::widget::{Operation, Tree};
use iced::advanced::{layout, mouse, renderer, Clipboard, Layout, Shell, Widget};
use iced::widget::text_editor::{self, Content};
use iced::{window, Element, Event, Length, Rectangle, Renderer, Size, Theme};
use objc::declare::ClassDecl;
use objc::runtime::{Class, Object, Sel, BOOL, NO, YES};
use objc::{msg_send, sel, sel_impl, Encode, Encoding};

use super::ime_range::utf8_range;
use super::state::UiMessage;
use super::{byte_offset_to_position, position_to_byte_offset};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Editor {
    Composer(u64),
    Task,
}

#[derive(Debug, Clone)]
pub(crate) struct Replacement {
    editor: Editor,
    before: String,
    range: Range<usize>,
    text: String,
}

impl Replacement {
    pub(super) fn prepare(
        self,
        editor: Editor,
        content: &mut Content,
    ) -> Option<text_editor::Action> {
        if self.editor != editor || content.text() != self.before {
            return None;
        }
        content.move_to(text_editor::Cursor {
            position: byte_offset_to_position(&self.before, self.range.end),
            selection: (!self.range.is_empty())
                .then(|| byte_offset_to_position(&self.before, self.range.start)),
        });
        Some(text_editor::Action::Edit(
            if self.text.is_empty() && !self.range.is_empty() {
                text_editor::Edit::Delete
            } else {
                text_editor::Edit::Paste(Arc::new(self.text))
            },
        ))
    }
}

#[repr(C)]
#[derive(Clone, Copy)]
struct NsRange {
    location: usize,
    length: usize,
}

unsafe impl Encode for NsRange {
    fn encode() -> Encoding {
        // NSRange is two NSUInteger values on both supported macOS architectures.
        unsafe { Encoding::from_str("{_NSRange=QQ}") }
    }
}

const NS_NOT_FOUND: usize = isize::MAX as usize;
const NS_UTF8_ENCODING: usize = 4;

#[repr(transparent)]
#[derive(Clone, Copy)]
struct ActualRange(*mut NsRange);

unsafe impl Encode for ActualRange {
    fn encode() -> Encoding {
        unsafe { Encoding::from_str("^{_NSRange=QQ}") }
    }
}

struct Snapshot {
    text: String,
    selection: NsRange,
}

#[derive(Default)]
struct InputState {
    allowed: Option<Editor>,
    snapshot: Option<Snapshot>,
    replacements: VecDeque<Replacement>,
}

thread_local! {
    static INPUT: RefCell<InputState> = RefCell::new(InputState::default());
}

pub(super) fn allow_editor(editor: Option<Editor>) {
    INPUT.with_borrow_mut(|input| {
        if input.allowed != editor {
            *input = InputState {
                allowed: editor,
                ..InputState::default()
            };
        }
    });
}

fn sync_editor(editor: Editor, content: &Content, focused: bool) {
    INPUT.with_borrow_mut(|input| {
        if input.allowed != Some(editor) {
            return;
        }
        if !focused {
            input.snapshot = None;
            input.replacements.clear();
        } else if input.replacements.is_empty() {
            let text = content.text();
            let cursor = content.cursor();
            let position = position_to_byte_offset(&text, cursor.position);
            let anchor = cursor.selection.map_or(position, |selection| {
                position_to_byte_offset(&text, selection)
            });
            let start = position.min(anchor);
            let end = position.max(anchor);
            let selection = NsRange {
                location: text[..start].encode_utf16().count(),
                length: text[start..end].encode_utf16().count(),
            };
            input.snapshot = Some(Snapshot { text, selection });
        }
    });
}

pub(super) fn install(window: &dyn window::Window) {
    use window::raw_window_handle::RawWindowHandle;

    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return;
    };
    let view = handle.ns_view.cast::<Object>();
    // The raw view belongs to this AppKit window. The subclass adds no instance
    // variables and is installed only on the application's own Winit view.
    unsafe {
        let class = view.as_ref().class();
        if class.name() != "WinitView" {
            return;
        }
        let bridge = if let Some(existing) = Class::get("THKChatInputView") {
            existing
        } else {
            let Some(mut subclass) = ClassDecl::new("THKChatInputView", class) else {
                return;
            };
            subclass.add_method(
                sel!(selectedRange),
                selected_range as extern "C" fn(&Object, Sel) -> NsRange,
            );
            subclass.add_method(
                sel!(attributedSubstringForProposedRange:actualRange:),
                attributed_substring
                    as extern "C" fn(&Object, Sel, NsRange, ActualRange) -> *mut Object,
            );
            subclass.add_method(
                sel!(insertText:replacementRange:),
                insert_text as extern "C" fn(&Object, Sel, *mut Object, NsRange),
            );
            subclass.register()
        };
        object_setClass(view.as_ptr(), bridge);
    }
}

extern "C" {
    fn object_setClass(object: *mut Object, class: *const Class) -> *const Class;
}

fn original_class() -> &'static Class {
    Class::get("WinitView").expect("the input bridge subclasses WinitView")
}

extern "C" fn selected_range(view: &Object, _: Sel) -> NsRange {
    unsafe {
        let marked: BOOL = msg_send![view, hasMarkedText];
        if marked == NO {
            if let Some(range) =
                INPUT.with_borrow(|input| input.snapshot.as_ref().map(|s| s.selection))
            {
                return range;
            }
        }
        msg_send![super(view, original_class()), selectedRange]
    }
}

extern "C" fn attributed_substring(
    view: &Object,
    _: Sel,
    proposed: NsRange,
    actual: ActualRange,
) -> *mut Object {
    let (tracked, text) = INPUT.with_borrow(|input| match &input.snapshot {
        Some(snapshot) => (
            true,
            snapshot
                .text
                .encode_utf16()
                .count()
                .checked_sub(proposed.location)
                .and_then(|available| {
                    let range = NsRange {
                        location: proposed.location,
                        length: proposed.length.min(available),
                    };
                    utf8_range(&snapshot.text, range.location, range.length)
                        .map(|bytes| (snapshot.text[bytes].to_owned(), range))
                }),
        ),
        None => (false, None),
    });
    unsafe {
        let marked: BOOL = msg_send![view, hasMarkedText];
        if !tracked || marked == YES {
            return msg_send![super(view, original_class()),
                attributedSubstringForProposedRange:proposed actualRange:actual];
        }
        let Some((text, returned_range)) = text else {
            return ptr::null_mut();
        };
        if !actual.0.is_null() {
            actual.0.write(returned_range);
        }
        let string: *mut Object = msg_send![class("NSString"), alloc];
        let string: *mut Object = msg_send![string, initWithBytes:text.as_ptr() length:text.len() encoding:NS_UTF8_ENCODING];
        let attributed: *mut Object = msg_send![class("NSAttributedString"), alloc];
        let attributed: *mut Object = msg_send![attributed, initWithString:string];
        let _: () = msg_send![string, release];
        msg_send![attributed, autorelease]
    }
}

fn class(name: &str) -> &'static Class {
    Class::get(name).expect("Foundation class")
}

extern "C" fn insert_text(view: &Object, _: Sel, value: *mut Object, replacement_range: NsRange) {
    unsafe {
        let marked: BOOL = msg_send![view, hasMarkedText];
        let string = if value.is_null() {
            None
        } else {
            let attributed: BOOL = msg_send![value, isKindOfClass:class("NSAttributedString")];
            let value: *mut Object = if attributed == YES {
                msg_send![value, string]
            } else {
                value
            };
            let bytes: *const u8 = msg_send![value, UTF8String];
            let length: usize = msg_send![value, lengthOfBytesUsingEncoding:NS_UTF8_ENCODING];
            (!bytes.is_null())
                .then(|| std::slice::from_raw_parts(bytes, length))
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
        };

        let queued = marked == NO
            && string.is_some_and(|text| {
                if text.chars().next().is_some_and(char::is_control) {
                    return false;
                }
                INPUT.with_borrow_mut(|input| {
                    let (Some(editor), Some(snapshot)) = (input.allowed, input.snapshot.as_mut())
                    else {
                        return false;
                    };
                    let replacement_range = if replacement_range.location == NS_NOT_FOUND {
                        // An unmarked Unicode commit may be generated directly
                        // by the input method instead of the physical key.
                        if text.is_ascii() {
                            return false;
                        }
                        snapshot.selection
                    } else {
                        replacement_range
                    };
                    let Some(range) = utf8_range(
                        &snapshot.text,
                        replacement_range.location,
                        replacement_range.length,
                    ) else {
                        return false;
                    };
                    let before = snapshot.text.clone();
                    snapshot.text.replace_range(range.clone(), text);
                    snapshot.selection = NsRange {
                        location: replacement_range.location + text.encode_utf16().count(),
                        length: 0,
                    };
                    input.replacements.push_back(Replacement {
                        editor,
                        before,
                        range,
                        text: text.to_owned(),
                    });
                    true
                })
            });
        if queued {
            // Winit 0.30 emits Commit only after marked text. Prime its marked
            // state so the modeless replacement is delivered once and the
            // original physical keystroke is suppressed.
            let placeholder: *mut Object =
                msg_send![class("NSString"), stringWithUTF8String:c" ".as_ptr()];
            let selected = NsRange {
                location: 0,
                length: 0,
            };
            let unspecified = NsRange {
                location: NS_NOT_FOUND,
                length: 0,
            };
            let _: () = msg_send![view, setMarkedText:placeholder selectedRange:selected replacementRange:unspecified];
        }
        let _: () = msg_send![super(view, original_class()), insertText:value replacementRange:replacement_range];
    }
}

pub(super) fn editor<'a>(
    input: impl Into<Element<'a, UiMessage>>,
    content: &'a Content,
    editor: Editor,
) -> Element<'a, UiMessage> {
    Element::new(InputEditor {
        child: input.into(),
        content,
        editor,
    })
}

struct InputEditor<'a> {
    child: Element<'a, UiMessage>,
    content: &'a Content,
    editor: Editor,
}

impl InputEditor<'_> {
    fn sync(&self, tree: &Tree) {
        let focused = tree.children[0]
            .state
            .downcast_ref::<text_editor::State<PlainText>>()
            .is_focused();
        sync_editor(self.editor, self.content, focused);
    }
}

impl Widget<UiMessage, Theme, Renderer> for InputEditor<'_> {
    fn children(&self) -> Vec<Tree> {
        vec![Tree::new(self.child.as_widget())]
    }

    fn diff(&self, tree: &mut Tree) {
        tree.diff_children(&[self.child.as_widget()]);
    }

    fn size(&self) -> Size<Length> {
        self.child.as_widget().size()
    }

    fn layout(
        &mut self,
        tree: &mut Tree,
        renderer: &Renderer,
        limits: &layout::Limits,
    ) -> layout::Node {
        let node = self
            .child
            .as_widget_mut()
            .layout(&mut tree.children[0], renderer, limits);
        self.sync(tree);
        node
    }

    fn operate(
        &mut self,
        tree: &mut Tree,
        layout: Layout<'_>,
        renderer: &Renderer,
        operation: &mut dyn Operation,
    ) {
        self.child
            .as_widget_mut()
            .operate(&mut tree.children[0], layout, renderer, operation);
        self.sync(tree);
    }

    fn mouse_interaction(
        &self,
        tree: &Tree,
        layout: Layout<'_>,
        cursor: mouse::Cursor,
        viewport: &Rectangle,
        renderer: &Renderer,
    ) -> mouse::Interaction {
        self.child.as_widget().mouse_interaction(
            &tree.children[0],
            layout,
            cursor,
            viewport,
            renderer,
        )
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
        self.child.as_widget().draw(
            &tree.children[0],
            renderer,
            theme,
            style,
            layout,
            cursor,
            viewport,
        );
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
        if let Event::InputMethod(input_method::Event::Commit(text)) = event {
            let replacement =
                INPUT.with_borrow_mut(|input| {
                    if input.replacements.front().is_some_and(|pending| {
                        pending.editor == self.editor && pending.text == *text
                    }) {
                        input.replacements.pop_front()
                    } else {
                        None
                    }
                });
            if let Some(replacement) = replacement {
                shell.publish(UiMessage::MacImeReplacement(replacement));
                shell.capture_event();
                return;
            }
        }
        self.child.as_widget_mut().update(
            &mut tree.children[0],
            event,
            layout,
            cursor,
            renderer,
            clipboard,
            shell,
            viewport,
        );
        if matches!(event, Event::Window(window::Event::Unfocused)) {
            sync_editor(self.editor, self.content, false);
        } else if matches!(
            event,
            Event::Mouse(mouse::Event::ButtonPressed(_)) | Event::Window(window::Event::Focused)
        ) {
            self.sync(tree);
        }
    }
}
