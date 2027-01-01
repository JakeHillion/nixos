# Keeps a web page open on a Chromecast: cast.py NAME URL INTERFACE_ADDRESS
#
# Casting can't open a page by itself, so this uses DashCast, a public Cast app
# that shows one. Exits when it loses the Chromecast, to be started again.

import sys
import time

import pychromecast
import zeroconf
from pychromecast.config import APP_DASHCAST
from pychromecast.controllers.dashcast import DashCastController

name, url, address = sys.argv[1:]

casts, browser = pychromecast.get_listed_chromecasts(
    friendly_names=[name],
    zeroconf_instance=zeroconf.Zeroconf(interfaces=[address]),
)
if not casts:
    sys.exit(f"No Chromecast called {name}")
cast = casts[0]
cast.wait(timeout=20)
dashcast = DashCastController()
cast.register_handler(dashcast)
print(f"Connected to {name}", flush=True)

while cast.socket_client.is_connected:
    if cast.app_id != APP_DASHCAST:
        print(
            f"Opening the page, in place of {cast.app_display_name}",
            flush=True,
        )
        dashcast.load_url(url)
        time.sleep(15)
    time.sleep(5)
sys.exit(f"Lost {name}")
