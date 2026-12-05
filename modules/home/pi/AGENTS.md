# Your configuration

Your configuration under ~/.pi (settings.json, models.json, agents/,
extensions/, web-search.json and this file) comes from the
JakeHillion/nixos repository, in modules/home/pi/default.nix. Every deploy
replaces the settings.json fields that repository declares, and every other
file in that list, so changes made to them here don't last.

When asked to change how Pi is configured, or when you notice something in
your own configuration worth changing, don't edit those files. Propose the
change to modules/home/pi/default.nix, and make it in the repository only
when asked, following that repository's own instructions. A choice that
should last only for this session needs no change: use /model, /thinking or
/settings without saving it as a default.
