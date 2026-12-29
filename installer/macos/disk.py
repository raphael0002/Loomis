# The disk image's window, for dmgbuild (package.sh): the app on the left, an arrow, Applications on
# the right. The arrow and the line about "Open Anyway" are in the picture, which stands on these
# places (640 by 400); its @2x twin is taken along. Nothing here may write on the app itself, as
# hiding its extension would: the signature no longer holds then.
import os.path

here = defines["here"]
app = defines["app"]

format = "ULMO"
files = [app]
symlinks = {"Applications": "/Applications"}
icon = os.path.join(app, "Contents/Resources/Loomis.icns")
background = os.path.join(here, "../art/disk.png")
window_rect = ((240, 160), (640, 400))
default_view = "icon-view"
icon_size = 104
text_size = 13
icon_locations = {os.path.basename(app): (170, 178), "Applications": (470, 178)}
