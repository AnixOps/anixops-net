//! What the window is told, what it knows about the mesh and the answers about it.

use super::*;

/// What the window knows about the mesh and what the user asked of it.
pub(super) struct MeshState {
    /// The made-up network of `--demo-mesh`, which replaces the daemon's answer to `mesh_status`.
    pub(super) demo: bool,
    pub(super) variant: Option<&'static str>,
    /// The daemon last said it has a mesh. With the demo this decides whether the sidebar shows the entry.
    pub(super) available: bool,
    /// The daemon said it has no mesh.
    pub(super) unavailable: bool,
    /// A notice stands (`view.mesh_entry`): the sidebar's row has the dot.
    pub(super) attention: bool,
    /// The last round of answers; `None` until the daemon has given one.
    pub(super) answers: Option<MeshAnswers>,
    /// What the list is narrowed by.
    pub(super) query: MeshQuery,
    /// The error code of the last refused press of the join switch.
    pub(super) refusal: Option<String>,
    /// The daemon is joining (`Some(true)`) or leaving (`Some(false)`) the network the user chose.
    pub(super) joining: Option<bool>,
    /// A question about the mesh is out; the next one waits for its answer.
    pub(super) asking: Arc<AtomicBool>,
    /// Changes the page has sent that the core has not answered yet. A round answered meanwhile was asked before
    /// the change took, and shows the network as it was: a switch the user just turned would turn back.
    pub(super) changing: u32,
    /// A round was out when the last change ended: its answer is dropped and the network asked for again.
    pub(super) recheck: bool,
}

#[derive(Debug)]
pub(super) enum Show {
    Page(usize),
    /// The link to the daemon changed.
    Core(LinkState),
    /// Time to ask the daemon how things are.
    Tick,
    /// The daemon tells the window to show a notification: its title and its words.
    Notice(String, String),
    /// The daemon asks the user to confirm an action an AI tool asked for, and waits for the answer.
    Confirm(Value, Sender<Result<Value, String>>),
    /// The daemon's answer to that.
    Overview(Result<Overview, String>),
    /// The daemon's routing mode and TUN mode.
    Network(u64, Result<net::Network, String>),
    /// The user chose a routing mode or turned TUN mode on or off.
    NetworkAsk(NetworkChange),
    /// The daemon finished that, or could not.
    NetworkDone(Result<(), String>),
    /// The user pressed the overview's button.
    Press,
    /// The daemon finished what the button asked for, or could not.
    Pressed(Result<(), String>),
    /// The daemon's node list for a search.
    Proxies(String, Result<Proxies, String>),
    /// The user asked for something on the proxies page.
    Ask(Asked),
    /// The daemon finished that, or could not. The number is the [`Shell::era`] it was asked in.
    Done(u32, Action, Result<String, String>),
    /// The daemon's subscriptions.
    Subscriptions(Result<Vec<Subscription>, String>),
    /// The daemon finished what was asked of a subscription, or could not; the number as in `Done`. With
    /// it, the subscriptions as they are after that, if the daemon said.
    Changed(u32, Change, Result<(), String>, Option<Vec<Subscription>>),
    /// The daemon's policy groups.
    Groups(Result<Vec<Group>, String>),
    /// Whether the daemon sends all traffic directly.
    Egress(Result<bool, String>),
    /// The daemon uses the member chosen for a policy group, or could not; the number as in `Done`. With
    /// it, the groups as they are after that, if the daemon said.
    Chose(u32, Choice, Result<(), String>, Option<Vec<Group>>),
    /// The daemon's details of the node whose button was pressed; the number as in `Done`.
    Node(u32, Result<Details, String>),
    /// What the daemon said to a change of the node with this id: whether it saved it (`Ok(None)`), why
    /// it will not (`Ok(Some(..))`, in the window's language), or that it could not be asked. With it, the
    /// node as it is after that, if the daemon said.
    Saved(u32, String, Result<Option<String>, String>, Option<Details>),
    /// The daemon removed the node with this id, or could not.
    Removed(u32, String, Result<(), String>),
    /// What a checkup found, by its number, or why it did not work.
    Checked(u32, Result<Vec<checkup::Section>, String>),
    /// The user asked for something in the list of open connections.
    Connections(connection_list::Wish),
    /// The daemon's open connections for a search; the number as in `Done`.
    Listed(u32, String, Result<connections::List, String>),
    /// The daemon closed the connection with this id (all of them for `None`), or could not; the number as
    /// in `Done`.
    Closed(u32, Option<u64>),
    /// The daemon's answers about the mesh to a question asked in this era with this query.
    Mesh(u32, MeshQuery, MeshReply),
    /// The user asked for something on the mesh page.
    MeshAsk(MeshAsked),
    /// The daemon finished joining or leaving, or could not; with the code of why it would not.
    MeshJoined(u32, Option<String>),
    /// The mesh page is sending a change to the core.
    MeshChanging,
    /// A change the mesh page sent was answered, taken (`true`) or refused: the network as it is after this is
    /// asked for now.
    MeshChanged(bool),
}

/// What came of asking the daemon about the mesh.
#[derive(Debug)]
pub(super) enum MeshReply {
    /// The daemon has no mesh (it refused the question).
    Unavailable,
    /// The question did not get through; it is asked again at the next tick.
    Failed,
    /// Only the status and the entry's attention were asked for (the mesh page is not shown).
    Status(Box<mesh::Status>, bool),
    /// The whole round.
    Round(Box<MeshAnswers>),
}
