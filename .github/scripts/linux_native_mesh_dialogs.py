"""AT-SPI coverage for the Linux mesh network editor."""

from gi.repository import Atspi, GLib


def check_edit_network(start, showing, press, walk, until, text, buttons):
    app = start("--mesh-variant", "edit", "--size", "1080x800")
    until("the editable demo network", lambda: showing(app, "ams-gw"))
    press(app, text("mesh.menu"), (*buttons, "menu button"))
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
