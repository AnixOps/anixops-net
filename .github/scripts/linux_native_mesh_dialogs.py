"""AT-SPI coverage for the Linux mesh network editor."""

from gi.repository import Atspi, GLib


def check_edit_network(start, showing, press, walk, until, text, buttons, language):
    # The window must run in the language whose wording is expected, not the one the mesh checks started with.
    app = start("--mesh-variant", "edit", "--size", "1080x800", language=language)
    until("the editable demo network", lambda: showing(app, "ams-gw"))
    menu_label = text("mesh.menu")

    def menu_action():
        menu = showing(app, menu_label, (*buttons, "menu button"))
        if menu is None:
            return None
        action = menu.get_action_iface()
        if action is not None and action.get_n_actions() > 0:
            return action

        # The named menu wrapper can expose zero actions. Its toggle child opens the popover.
        for index in range(menu.get_child_count()):
            child = menu.get_child_at_index(index)
            if child is None or child.get_role_name() not in buttons:
                continue
            states = child.get_state_set()
            if states.contains(Atspi.StateType.SHOWING) and states.contains(Atspi.StateType.SENSITIVE):
                action = child.get_action_iface()
                if action is not None and action.get_n_actions() > 0:
                    return action
        return None

    action = until(f"the visible {menu_label!r} menu to expose an action", menu_action)
    if not action.do_action(0):
        raise RuntimeError(f"{menu_label!r} could not be opened through the accessibility interface")
    press(app, text("mesh.network.edit"), buttons)
    title = text("mesh.edit.title").replace("{0}", "office")
    until("the edit dialog title to name the network", lambda: showing(app, title, ("label", "dialog")))
    for key in ("mesh.edit.keep_secret", "mesh.edit.reconnect"):
        until(f"the edit form to say {text(key)!r}", lambda: showing(app, text(key)))

    def listener():
        for row, _ in walk(app):
            if row.get_name() != text("mesh.edit.listen"):
                continue
            for node, _ in walk(row):
                try:
                    editor = node.get_editable_text_iface()
                except GLib.Error:
                    continue
                if editor is not None:
                    return node, editor
        return None

    def port(node):
        reader = node.get_text_iface()
        return Atspi.Text.get_text(reader, 0, Atspi.Text.get_character_count(reader))

    node, editor = until("the listening port field", listener)
    until("the saved listening port to be prefilled", lambda: port(node) == "11010")
    save = until("Save in the editor", lambda: showing(app, text("action.save"), buttons))
    if save.get_state_set().contains(Atspi.StateType.SENSITIVE):
        raise RuntimeError("an unchanged form must not reconnect the network")
    if not editor.set_text_contents(""):
        raise RuntimeError("the listening port field could not be cleared")
    until("the cleared listening port", lambda: port(node) == "")
    if save.get_state_set().contains(Atspi.StateType.SENSITIVE):
        raise RuntimeError("clearing the saved port alone must not enable Save")
    if not editor.set_text_contents("11011"):
        raise RuntimeError("the listening port field did not take the new value")

    def save_ready():
        save = showing(app, text("action.save"), buttons)
        return save is not None and save.get_state_set().contains(Atspi.StateType.SENSITIVE)

    # No replacement secret was entered. A valid port change can still be submitted.
    until("Save to be available with the secret left blank", save_ready)
    press(app, text("action.save"), buttons)
    until("the demo refusal to stay in the edit form", lambda: showing(app, text("mesh.failure.demo_change")))
    until("the refused edit to keep the new port", lambda: port(node) == "11011")
    until("Save to become available after the refusal", save_ready)


def check_edit_networks(languages, wording, start, showing, press, walk, until, buttons, stop_last):
    """Close the dialog opened before, then check the editor once in each language."""
    stop_last()
    for language in languages:
        check_edit_network(start, showing, press, walk, until, lambda key: wording[key][language], buttons, language)
        stop_last()


def check_remove_question(start, showing, press, until, text, buttons, fail):
    """The question that removes a network: its button is on from the start, and cancelling closes it."""
    app = start("--mesh-dialog", "remove")
    removing = until("the button that removes", lambda: showing(app, text("mesh.network.remove"), buttons))
    # The question names the network; nothing has to be typed before the answer is available.
    if not removing.get_state_set().contains(Atspi.StateType.SENSITIVE):
        fail("the button that removes the network is off; the question asks for nothing to be typed")
    press(app, text("action.cancel"), buttons)
    until("the question to be closed", lambda: showing(app, text("mesh.network.remove"), buttons) is None)
