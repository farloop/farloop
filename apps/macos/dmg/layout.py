"""Writes DS_Store: how the Finder shows the disk image's window.

Run it again only to change the layout: `pip install ds_store`, then
`python3 layout.py`. dmg.sh copies the file into the image as it is; building the image
needs neither Python nor this script.
"""
import os
from ds_store import DSStore

# The window's place on screen and its size, in points.
WINDOW = ((200, 160), (540, 380))
ICON = 112
# Where the middle of each icon sits, from the window's top left.
PLACES = {"Farloop.app": (150, 165), "Applications": (390, 165)}

path = os.path.join(os.path.dirname(os.path.abspath(__file__)), "DS_Store")
if os.path.exists(path):
    os.remove(path)
with DSStore.open(path, "w+") as store:
    store["."]["vSrn"] = ("long", 1)
    # A plain window: icons only, no sidebar or bars.
    store["."]["bwsp"] = {
        "WindowBounds": "{{%d, %d}, {%d, %d}}" % (WINDOW[0] + WINDOW[1]),
        "ShowSidebar": False, "ContainerShowSidebar": False, "SidebarWidth": 0, "PreviewPaneVisibility": False,
        "ShowToolbar": False, "ShowStatusBar": False, "ShowPathbar": False, "ShowTabView": False,
    }
    # Icon view, with the Finder's own background so that it follows light and dark.
    store["."]["icvp"] = {
        "viewOptionsVersion": 1, "backgroundType": 0, "backgroundColorRed": 1.0, "backgroundColorGreen": 1.0, "backgroundColorBlue": 1.0,
        "iconSize": float(ICON), "textSize": 13.0, "gridSpacing": 100.0, "gridOffsetX": 0.0, "gridOffsetY": 0.0,
        "arrangeBy": "none", "labelOnBottom": True, "showIconPreview": True, "showItemInfo": False,
        "scrollPositionX": 0.0, "scrollPositionY": 0.0,
    }
    store["."]["icvl"] = ("type", b"icnv")
    for name, place in PLACES.items():
        store[name]["Iloc"] = place
print("wrote", path)
