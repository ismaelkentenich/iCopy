//! What screen readers (Narrator, NVDA, JAWS) are told about the hand-drawn windows, through UI Automation.
//! Nothing is prepared until one of them asks.
use accesskit::{Action, ActionData, ActionHandler, ActionRequest, ActivationHandler, Affine, Live, Node, NodeId, Rect, Role, Toggled, TreeId, TreeInfo, TreeUpdate};
use accesskit_windows::{SubclassingAdapter, HWND};
use std::collections::{HashSet, VecDeque};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_PAINT};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Kind {
    #[default]
    Label,
    Heading,
    Button,
    Tab,
    Switch,
    Check,
    Radio,
    /// List of options that opens and closes.
    Combo,
    Input,
}

/// An element of the window.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Item {
    pub id: u64,
    pub kind: Kind,
    pub name: String,
    /// Chosen option or written text.
    pub value: Option<String>,
    pub hint: Option<String>,
    pub on: Option<Toggled>,
    pub open: Option<bool>,
    pub disabled: bool,
    /// Announced when it changes.
    pub live: bool,
    /// Can be pressed by the screen reader itself (not only with the keyboard).
    pub press: bool,
    /// Logical pixels.
    pub rect: (i32, i32, i32, i32),
}

/// Stable identifier of an element while the program runs.
pub fn id_of(what: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    what.hash(&mut h);
    // The first ones are for the window itself.
    h.finish() | 1 << 63
}

/// Text of several pieces as one phrase.
pub fn phrase<'a>(parts: impl IntoIterator<Item = &'a str>) -> String {
    let mut out: Vec<&str> = Vec::new();
    let arrow = |c: char| c.is_whitespace() || ('\u{2190}'..='\u{21FF}').contains(&c);
    for s in parts.into_iter().map(|s| s.trim_matches(arrow)) {
        if s.chars().any(char::is_alphanumeric) && !out.contains(&s) {
            out.push(s);
        }
    }
    // The initial drawn as the picture of an account.
    if out.len() > 1 {
        out.retain(|s| !s.chars().all(char::is_alphabetic) || s.chars().count() > 1);
    }
    out.join(", ")
}

const ROOT: NodeId = NodeId(1);
const TABS: NodeId = NodeId(2);

pub fn tree(title: &str, items: &[Item], focus: Option<u64>, scale: f32) -> TreeUpdate {
    let mut seen = HashSet::new();
    let mut nodes = Vec::with_capacity(items.len() + 2);
    let (mut children, mut tabs) = (Vec::new(), Vec::new());
    for i in items.iter().filter(|i| seen.insert(i.id)) {
        let mut n = Node::new(match i.kind {
            Kind::Label => Role::Label,
            Kind::Heading => Role::Heading,
            Kind::Button => Role::Button,
            Kind::Tab => Role::Tab,
            Kind::Switch => Role::Switch,
            Kind::Check => Role::CheckBox,
            Kind::Radio => Role::RadioButton,
            Kind::Combo => Role::ComboBox,
            Kind::Input => Role::TextInput,
        });
        // A label is its own content.
        if i.kind == Kind::Label {
            n.set_value(i.name.as_str());
        } else {
            n.set_label(i.name.as_str());
        }
        if let Some(v) = &i.value {
            n.set_value(v.as_str());
        }
        if let Some(h) = &i.hint {
            n.set_description(h.as_str());
        }
        if let Some(on) = i.on {
            if i.kind == Kind::Tab {
                n.set_selected(on == Toggled::True);
            } else {
                n.set_toggled(on);
            }
        }
        if let Some(open) = i.open {
            n.set_expanded(open);
            n.add_action(if open { Action::Collapse } else { Action::Expand });
        }
        if i.disabled {
            n.set_disabled();
        } else if !matches!(i.kind, Kind::Label | Kind::Heading) {
            n.add_action(Action::Focus);
            n.add_action(Action::ScrollIntoView);
            if i.press {
                n.add_action(Action::Click);
            }
            if i.kind == Kind::Input {
                n.add_action(Action::SetValue);
            }
        }
        if i.live {
            n.set_live(Live::Polite);
        }
        let (x, y, w, h) = i.rect;
        n.set_bounds(Rect { x0: x as f64, y0: y as f64, x1: (x + w) as f64, y1: (y + h) as f64 });
        if i.kind == Kind::Tab { &mut tabs } else { &mut children }.push(NodeId(i.id));
        nodes.push((NodeId(i.id), n));
    }
    if !tabs.is_empty() {
        let mut list = Node::new(Role::TabList);
        list.set_children(tabs);
        nodes.push((TABS, list));
        children.insert(0, TABS);
    }
    let mut root = Node::new(Role::Window);
    root.set_label(title);
    root.set_transform(Affine::scale(scale as f64));
    root.set_children(children);
    nodes.push((ROOT, root));
    let focus = focus.filter(|f| seen.contains(f)).map_or(ROOT, NodeId);
    TreeUpdate { nodes, tree: Some(TreeInfo::new(ROOT)), tree_id: TreeId::ROOT, focus }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Ask {
    Press,
    Focus,
    Show,
    Write(String),
}

type Requests = Arc<Mutex<VecDeque<(u64, Ask)>>>;

/// Window handle usable from any thread, to make it repaint.
#[derive(Clone, Copy)]
struct Waker(isize);

impl Waker {
    fn wake(self) {
        // Posted instead of `InvalidateRect`: what is invalidated while painting is forgotten when the painting ends.
        unsafe { PostMessageW(self.0 as _, WM_PAINT, 0, 0) };
    }
}

struct Activation(Arc<AtomicBool>, Waker);

impl ActivationHandler for Activation {
    fn request_initial_tree(&mut self) -> Option<TreeUpdate> {
        // The window may be in the middle of something: the content goes with the next repaint.
        self.0.store(true, Ordering::SeqCst);
        self.1.wake();
        None
    }
}

struct Actions(Requests, Waker);

impl ActionHandler for Actions {
    fn do_action(&mut self, r: ActionRequest) {
        let ask = match (r.action, r.data) {
            (Action::Click | Action::Expand | Action::Collapse, _) => Ask::Press,
            (Action::Focus, _) => Ask::Focus,
            (Action::ScrollIntoView, _) => Ask::Show,
            (Action::SetValue, Some(ActionData::Value(v))) => Ask::Write(v.into()),
            _ => return,
        };
        self.0.lock().unwrap().push_back((r.target_node.0, ask));
        self.1.wake();
    }
}

/// Link of a window with the screen readers. Must go before the window in its struct, to be closed first.
pub struct Access {
    adapter: SubclassingAdapter,
    active: Arc<AtomicBool>,
    requests: Requests,
    waker: Waker,
}

impl Access {
    /// The window must not have been shown yet.
    pub fn new(hwnd: isize) -> Access {
        let (active, requests, waker) = (Arc::new(AtomicBool::new(false)), Requests::default(), Waker(hwnd));
        let adapter = SubclassingAdapter::new(HWND(hwnd as _), Activation(active.clone(), waker), Actions(requests.clone(), waker));
        Access { adapter, active, requests, waker }
    }

    /// Someone is listening.
    pub fn active(&self) -> bool {
        self.active.load(Ordering::SeqCst)
    }

    /// The screen reader asked for something that `next` has not returned yet.
    pub fn pending(&self) -> bool {
        !self.requests.lock().unwrap().is_empty()
    }

    pub fn next(&self) -> Option<(u64, Ask)> {
        let mut q = self.requests.lock().unwrap();
        let r = q.pop_front();
        if !q.is_empty() {
            self.waker.wake();
        }
        r
    }

    pub fn update(&mut self, title: &str, items: &[Item], focus: Option<u64>, scale: f32) {
        if let Some(events) = self.adapter.update_if_active(|| tree(title, items, focus, scale)) {
            events.raise();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_screen_reader_gets_names_states_and_focus() {
        let item = |id, kind, name: &str| Item { id, kind, name: name.into(), press: true, ..Default::default() };
        let items = [
            item(10, Kind::Tab, "Home"),
            item(11, Kind::Label, "Up to date"),
            Item { on: Some(Toggled::True), ..item(12, Kind::Switch, "Start with Windows") },
            Item { press: false, ..item(13, Kind::Button, "Hold to free up") },
            item(12, Kind::Button, "repeated identifier"),
        ];
        let tree = accesskit_consumer::Tree::new(tree("iCopy", &items, Some(12), 1.5), true);
        let state = tree.state();
        let focus = state.focus().unwrap();
        assert_eq!((focus.label().as_deref(), focus.toggled()), (Some("Start with Windows"), Some(Toggled::True)));
        let all: Vec<_> = state.root().children().collect();
        assert_eq!(all.len(), 4, "tab list, label, switch, and button");
        assert_eq!(all[1].value().as_deref(), Some("Up to date"));
    }

    #[test]
    fn phrases_leave_out_ornaments() {
        assert_eq!(phrase(["M", "me@example.com", "\u{203A}", " Up to date "]), "me@example.com, Up to date");
        assert_eq!(phrase(["5"]), "5");
        assert_eq!(phrase(["Open \u{2197}"]), "Open");
    }
}
