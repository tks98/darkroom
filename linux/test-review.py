"""Read-only AT-SPI check. Leave focus on the exposure scale or checkbox."""
import re
import time

import gi

gi.require_version("Atspi", "2.0")
from gi.repository import Atspi


def children(node):
    for index in range(node.get_child_count()):
        child = node.get_child_at_index(index)
        if child is not None:
            yield child


def descendants(node):
    for child in children(node):
        yield child
        yield from descendants(child)


def descriptions(node):
    # GTK can expose DescribedBy as a relation instead of flattened text.
    yield node.get_description() or ""
    for rel in node.get_relation_set():
        if rel.get_relation_type() == Atspi.RelationType.DESCRIBED_BY:
            for idx in range(rel.get_n_targets()):
                yield rel.get_target(idx).get_name() or ""


def check():
    dialogs = [
        win for app in children(Atspi.get_desktop(0)) for win in children(app)
        if win.get_name() == "Review exposures"
    ]
    if len(dialogs) != 1:
        raise SystemExit("Open one Review exposures dialog in Darkroom.")
    controls = list(descendants(dialogs[0]))
    slider, = [c for c in controls if c.get_role() == Atspi.Role.SLIDER]
    include, = [c for c in controls if c.get_role() == Atspi.Role.CHECK_BOX]
    match = re.fullmatch(r"Include exposure (\d+) of (\d+) · (\d+) kept", include.get_name())
    if not match or slider.get_name() != "Exposure":
        raise SystemExit("Exposure number, inclusion or selection count is missing.")
    current, total, kept = map(int, match.groups())
    if slider.get_current_value() != current or not 1 <= current <= total or kept > total:
        raise SystemExit("The slider and checkbox disagree on the selection.")
    if not any(c.get_state_set().contains(Atspi.StateType.FOCUSED) for c in [slider, include]):
        raise SystemExit("Expected focus on Exposure or Include exposure.")
    captions = [
        {text for text in descriptions(control) if "FWHM" in text and "Background" in text}
        for control in [slider, include]
    ]
    if not captions[0].intersection(captions[1]):
        raise SystemExit("The two controls must describe the same exposure quality and warnings.")
    print(f"PASS. Exposure {current} of {total}, {kept} kept. AT-SPI focus and descriptions agree.")


print("Switch to Review exposures within five seconds.", flush=True)
time.sleep(5)
Atspi.init()
try:
    check()
finally:
    Atspi.exit()
