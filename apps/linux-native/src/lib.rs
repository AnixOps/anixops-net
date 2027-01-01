//! The native Linux window of AnixOps Net (preview).
//!
//! What the window shows and how it is started lives here without GTK, so it is tested on every system:
//! the pages ([`sections`]), the launch options ([`launch`]) and what the overview and proxies pages show
//! ([`overview`], [`network`], [`settings`], [`settings_update`], [`connections`], [`path_latency`], [`proxies`], [`subscriptions`], [`groups`], [`node`], [`checkup`], [`mesh`], [`mesh_own`], [`mesh_table`], [`extensions`], [`environments`]). The wording comes from the catalogue all native windows share (`client-strings`). The
//! window itself ([`window`], [`overview_page`], [`path_latency_page`], [`proxies_page`], [`extensions_page`], [`mesh_page`], [`mesh_detail`], [`mesh_paths_page`], [`mesh_own_page`], [`mesh_dialogs`], [`layout_dump`]) needs GTK 4 and libadwaita and is only built with the `gui`
//! feature, on Linux.

pub mod agent_confirm;
pub mod app_links;
pub mod app_mode;
pub mod capture;
pub mod checkup;
pub mod connections;
pub mod core_compat;
pub mod environments;
pub mod extensions;
pub mod groups;
pub mod launch;
pub mod mesh;
pub mod mesh_own;
pub mod mesh_table;
pub mod network;
pub mod node;
pub mod overview;
pub mod overview_panels;
pub mod path_latency;
pub mod proxies;
pub mod rules;
pub mod sections;
pub mod settings;
pub mod settings_cli;
pub mod settings_gateway;
pub mod settings_update;
pub mod subscriptions;

#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod activity_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod agent_confirm_dialog;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod app_links_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod connection_list;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod environment_dialog;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod extensions_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod first_run_dialog;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod group_list;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod layout_dump;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod list_keys;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod mesh_detail;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod mesh_dialogs;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod mesh_own_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod mesh_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod mesh_paths_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod node_dialog;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod optical;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod overview_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod overview_panels_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod path_latency_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod proxies_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod requests_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod rules_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod settings_gateway_page;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod settings_window;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod subscription_list;
#[cfg(all(feature = "gui", target_os = "linux"))]
pub mod window;

pub use client_strings::Language;

/// The application id: the name on the session bus, the desktop file and the window class.
pub const APP_ID: &str = "io.anixops.net";
