//! The rows of the member table.

use super::*;

/// The heading of a group: the line of another region, or the name of a group with its count and worst state.
/// The row is named so that the focus can come back to it.
pub(super) fn group_header(
    words: &Words,
    title: &str,
    group: &GroupShown,
    open: bool,
    columns: &Columns,
    sizes: &Sizes,
) -> gtk::ListBoxRow {
    let separated = false;
    let row = match &group.summary {
        Some(summary) => summary_row(words, title, summary, open, separated, columns, sizes),
        None => heading_row(title, group, open, separated),
    };
    row.set_widget_name(&format!("mesh-group-{}", group.key));
    row.update_property(&[
        gtk::accessible::Property::Label(title),
        gtk::accessible::Property::Description(
            words
                .get(if open {
                    "mesh.expanded"
                } else {
                    "mesh.collapsed"
                })
                .as_str(),
        ),
    ]);
    row
}

/// The heading of a group that is not another region: its name, how many members and the worst thing in it.
fn heading_row(title: &str, group: &GroupShown, open: bool, separated: bool) -> gtk::ListBoxRow {
    let row = line();
    row.append(&arrow(open));
    let name = gtk::Label::new(Some(title));
    name.set_xalign(0.0);
    name.add_css_class("heading");
    name.set_valign(gtk::Align::BaselineFill);
    row.append(&name);
    let detail = [group.count.as_deref(), group.detail.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    // The count is the name's pair on one line: the same size and the same baseline, quieter only by its colour.
    let note = quiet(detail.as_str());
    note.set_valign(gtk::Align::BaselineFill);
    note.set_hexpand(true);
    row.append(&note);
    frame_with(&row, &name, &[&note], separated, ROW_HEIGHT)
}

/// Another region as one line: its name, whether it can be reached, the way out and the latency.
fn summary_row(
    words: &Words,
    title: &str,
    summary: &SummaryShown,
    open: bool,
    separated: bool,
    columns: &Columns,
    sizes: &Sizes,
) -> gtk::ListBoxRow {
    let row = line();
    row.append(&arrow(open));
    let name = gtk::Label::new(Some(title));
    name.set_xalign(0.0);
    name.add_css_class("heading");
    row.append(&name);
    row.append(&dot(summary.state_tone));
    let state = gtk::Label::new(Some(summary.state.as_str()));
    state.set_xalign(0.0);
    // The dot says the state; the word is in the colour of the text.
    row.append(&state);
    let detail = [summary.via.as_deref(), summary.detail.as_deref()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let note = quiet(&detail);
    note.set_hexpand(true);
    row.append(&note);
    let mut also = vec![state, note];
    if let Some(entry) = columns
        .shown()
        .find(|entry| entry.column == Column::Latency)
    {
        let (latency, number) = latency_cell(
            sizes.of(Column::Latency),
            &summary.latency,
            summary.latency_tone,
            Column::Latency.chars(entry.width),
        );
        latency.set_tooltip_text(Some(words.get("mesh.column.latency").as_str()));
        row.append(&latency);
        also.push(number);
    }
    let also: Vec<&gtk::Label> = also.iter().collect();
    frame_with(&row, &name, &also, separated, ROW_HEIGHT)
}

/// A summary range of another region: its network, its kind and the latency.
pub(super) fn range_row(
    range: &crate::mesh::RangeShown,
    columns: &Columns,
    sizes: &Sizes,
) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    row.append(&dot(range.state));
    let text = gtk::Label::new(Some(range.text.as_str()));
    text.set_xalign(0.0);
    text.add_css_class("numeric");
    text.add_css_class("monospace");
    row.append(&text);
    let kind = quiet(range.kind.as_ref().map_or("", |kind| kind.text.as_str()));
    kind.set_hexpand(true);
    row.append(&kind);
    let mut also = vec![kind];
    if let Some(entry) = columns
        .shown()
        .find(|entry| entry.column == Column::Latency)
    {
        let (latency, number) = latency_cell(
            sizes.of(Column::Latency),
            &range.latency,
            range.latency_tone,
            Column::Latency.chars(entry.width),
        );
        row.append(&latency);
        also.push(number);
    }
    let also: Vec<&gtk::Label> = also.iter().collect();
    let row = frame_with(&row, &text, &also, true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(range.text.as_str())]);
    row
}

/// One member: the arrow when it unfolds, the dot of its state, its name with its role and marks, and its columns.
#[allow(clippy::too_many_arguments)]
pub(super) fn member_row(
    words: &Words,
    member: &RowShown,
    expandable: bool,
    open: bool,
    separated: bool,
    columns: &Columns,
    sizes: &Sizes,
    toggle: Option<Rc<dyn Fn()>>,
) -> gtk::ListBoxRow {
    let row = line();
    match toggle {
        Some(press) if expandable => row.append(&toggle_button(words, &member.name, open, press)),
        _ => row.append(&spacer(ARROW)),
    }
    row.append(&dot(member.state));
    let name = gtk::Label::new(Some(member.name.as_str()));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    name.set_tooltip_text(Some(member.tooltip.as_str()));
    // The role is a neutral tag after the name (N34); what else the member says about itself (that it is this
    // device, what it holds) is quiet text, and the marks are a status and have the warning colour.
    let role = member
        .tags
        .first()
        .filter(|tag| tag.tone == Tone::Accent)
        .map(|tag| tag.text.as_str());
    let quiet_tags: Vec<&Tag> = member
        .tags
        .iter()
        .skip(usize::from(role.is_some()))
        .filter(|tag| tag.tone != Tone::Warning)
        .collect();
    let marks: Vec<&Tag> = member
        .tags
        .iter()
        .filter(|tag| tag.tone == Tone::Warning)
        .collect();
    let mut quiet_text = tag_text(&quiet_tags);
    if let Some(contains) = &member.contains {
        if !quiet_text.is_empty() {
            quiet_text.push_str(" · ");
        }
        quiet_text.push_str(contains);
    }
    let tags = quiet(&quiet_text);
    tags.set_visible(!quiet_text.is_empty());
    let mark_text = tag_text(&marks);
    let flags = gtk::Label::new(Some(mark_text.as_str()));
    flags.set_xalign(0.0);
    flags.set_ellipsize(gtk::pango::EllipsizeMode::End);
    paint(&flags, Tone::Warning);
    flags.set_visible(!mark_text.is_empty());
    let who = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    who.set_hexpand(true);
    who.append(&name);
    if let Some(role) = role {
        // Not one of the texts the row is centred by: the tag is a badge, with a frame of its own.
        who.append(&role_tag(role).0);
    }
    who.append(&tags);
    who.append(&flags);
    row.append(&who);
    let mut also = vec![tags, flags];
    for entry in columns.shown() {
        let chars = entry.column.chars(entry.width);
        match entry.column {
            Column::Address => {
                let address = data_cell(&member.address, chars, true, true);
                sizes.of(entry.column).add_widget(&address);
                row.append(&address);
                also.push(address);
            }
            Column::Connection => {
                let connection = cell(&member.connection, chars, false, false);
                sizes.of(entry.column).add_widget(&connection);
                row.append(&connection);
                also.push(connection);
            }
            Column::Transport => {
                let transport = data_cell(&member.transport, chars, false, false);
                sizes.of(entry.column).add_widget(&transport);
                row.append(&transport);
                also.push(transport);
            }
            Column::Latency => {
                let (latency, number) = latency_cell(
                    sizes.of(entry.column),
                    &member.latency,
                    member.latency_tone,
                    chars,
                );
                row.append(&latency);
                also.push(number);
            }
            // The columns of the subnets are not the members'.
            Column::Type | Column::Advertiser | Column::Region => {}
        }
    }

    // Every text of the row counts, as it does in the row's text block: a name without an ascender is lower
    // than the connection beside it, and a mark in another font is higher than both.
    let also: Vec<&gtk::Label> = also.iter().collect();
    let frame = frame_with(&row, &name, &also, separated, ROW_HEIGHT);
    frame.set_widget_name(&format!("mesh-row-{}", member.id));
    let mut description = vec![
        member.address.clone(),
        member.connection.clone(),
        member.latency.clone(),
    ];
    if let Some(role) = role {
        description.insert(0, role.to_owned());
    }
    if !mark_text.is_empty() {
        description.push(mark_text);
    }
    if expandable {
        description.push(words.get(if open {
            "mesh.expanded"
        } else {
            "mesh.collapsed"
        }));
    }
    frame.update_property(&[
        gtk::accessible::Property::Label(member.name.as_str()),
        gtk::accessible::Property::Description(description.join(", ").as_str()),
    ]);
    frame
}

/// One subnet: the arrow when it unfolds, the dot of its state, its address (with the name the panel gave it and
/// what is wrong with it) and its columns: the type as a tag, the advertiser, the region and the latency.
#[allow(clippy::too_many_arguments)]
pub(super) fn subnet_row(
    words: &Words,
    subnet: &SubnetShown,
    expandable: bool,
    open: bool,
    separated: bool,
    columns: &Columns,
    sizes: &Sizes,
    toggle: Option<Rc<dyn Fn()>>,
) -> gtk::ListBoxRow {
    let row = line();
    match toggle {
        Some(press) if expandable => {
            row.append(&toggle_button(words, &subnet.display, open, press))
        }
        _ => row.append(&spacer(ARROW)),
    }
    row.append(&dot(subnet.state));
    // An address is something to compare and copy: the monospace face, in the weight of every text (N11). A subnet
    // the panel named is written as that name, and the address follows it as secondary text.
    let first = subnet.label.as_deref().unwrap_or(subnet.display.as_str());
    let name = gtk::Label::new(Some(first));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    if subnet.label.is_none() {
        name.add_css_class("monospace");
        name.add_css_class("numeric");
    }
    name.set_tooltip_text(Some(subnet.display.as_str()));
    let label = quiet(if subnet.label.is_some() {
        subnet.display.as_str()
    } else {
        ""
    });
    label.add_css_class("monospace");
    label.add_css_class("numeric");
    label.set_visible(subnet.label.is_some());
    let mark_text = subnet.marks.join(" · ");
    let marks = gtk::Label::new(Some(mark_text.as_str()));
    marks.set_xalign(0.0);
    marks.set_ellipsize(gtk::pango::EllipsizeMode::End);
    paint(&marks, Tone::Warning);
    marks.set_visible(!mark_text.is_empty());
    let who = gtk::Box::new(gtk::Orientation::Horizontal, 8);
    who.set_hexpand(true);
    who.append(&name);
    who.append(&label);
    who.append(&marks);
    row.append(&who);
    let mut also = vec![label, marks];
    for entry in columns.shown() {
        let chars = entry.column.chars(entry.width);
        match entry.column {
            Column::Type => {
                // The type is a tag; a subnet of a LAN has none and says so with the quiet dash.
                match &subnet.kind {
                    Some(kind) => {
                        let width = cell("", chars, false, false);
                        let (tag, _) = role_tag(kind);
                        tag.set_halign(gtk::Align::Start);
                        let both = gtk::Overlay::new();
                        both.set_child(Some(&width));
                        both.add_overlay(&tag);
                        both.set_measure_overlay(&tag, true);
                        sizes.of(entry.column).add_widget(&both);
                        row.append(&both);
                    }
                    None => {
                        let none = data_cell(crate::mesh::UNKNOWN, chars, false, false);
                        sizes.of(entry.column).add_widget(&none);
                        row.append(&none);
                        also.push(none);
                    }
                }
            }
            Column::Advertiser => {
                let advertiser = data_cell(&subnet.advertiser, chars, false, false);
                sizes.of(entry.column).add_widget(&advertiser);
                row.append(&advertiser);
                also.push(advertiser);
            }
            Column::Region => {
                let region = data_cell(&subnet.region, chars, false, false);
                sizes.of(entry.column).add_widget(&region);
                row.append(&region);
                also.push(region);
            }
            Column::Latency => {
                let (latency, number) = latency_cell(
                    sizes.of(entry.column),
                    &subnet.latency,
                    subnet.latency_tone,
                    chars,
                );
                row.append(&latency);
                also.push(number);
            }
            // The columns of the members are not the subnets'.
            Column::Address | Column::Connection | Column::Transport => {}
        }
    }
    let also: Vec<&gtk::Label> = also.iter().collect();
    let frame = frame_with(&row, &name, &also, separated, ROW_HEIGHT);
    frame.set_widget_name(&format!("mesh-subnet-{}", subnet.id));
    let mut description = vec![
        subnet.advertiser.clone(),
        subnet.region.clone(),
        subnet.latency.clone(),
    ];
    if let Some(kind) = &subnet.kind {
        description.insert(0, kind.clone());
    }
    if !mark_text.is_empty() {
        description.push(mark_text);
    }
    if expandable {
        description.push(words.get(if open {
            "mesh.expanded"
        } else {
            "mesh.collapsed"
        }));
    }
    frame.update_property(&[
        gtk::accessible::Property::Label(subnet.display.as_str()),
        gtk::accessible::Property::Description(description.join(", ").as_str()),
    ]);
    frame
}

/// What a member unfolds into: a virtual machine, a subnet or a named device, with its domain or address. What
/// the search found has the soft highlight of the brand behind its name, and is not set in another weight (H10).
pub(super) fn child_row(
    child: &crate::mesh::ChildShown,
    actions: &[gtk::Button],
) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    let icon = gtk::Image::from_icon_name(match child.kind.as_str() {
        "vm" => "computer-symbolic",
        "device" | "member" => "network-server-symbolic",
        _ => "network-wired-symbolic",
    });
    icon.set_pixel_size(DOT);
    icon.set_valign(gtk::Align::Center);
    icon.add_css_class("mesh-quiet");
    icon.set_accessible_role(gtk::AccessibleRole::Presentation);
    row.append(&icon);
    let name = gtk::Label::new(Some(child.name.as_str()));
    name.set_xalign(0.0);
    name.set_ellipsize(gtk::pango::EllipsizeMode::End);
    if child.matched {
        let found = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        found.add_css_class("mesh-match");
        found.append(&name);
        row.append(&found);
    } else {
        row.append(&name);
    }
    let detail = quiet(child.detail.as_deref().unwrap_or_default());
    detail.set_hexpand(true);
    detail.set_visible(child.detail.is_some());
    row.append(&detail);
    for action in actions {
        row.append(action);
    }
    let row = frame_with(&row, &name, &[&detail], true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(child.name.as_str())]);
    row
}

/// The row that shows the children the list cut off ("3 more").
pub(super) fn more_row(text: &str) -> gtk::ListBoxRow {
    let row = line();
    row.append(&spacer(ARROW));
    row.append(&spacer(DOT));
    let label = quiet(text);
    row.append(&label);
    let row = frame(&row, &label, true, CHILD_HEIGHT);
    row.update_property(&[gtk::accessible::Property::Label(text)]);
    row
}

/// The first widget of this name under `root`, if there is one.
pub(super) fn find_named(root: &impl IsA<gtk::Widget>, name: &str) -> Option<gtk::Widget> {
    let mut child = root.first_child();
    while let Some(widget) = child {
        if widget.widget_name() == name {
            return Some(widget);
        }
        if let Some(found) = find_named(&widget, name) {
            return Some(found);
        }
        child = widget.next_sibling();
    }
    None
}
