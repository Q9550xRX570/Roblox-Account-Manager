"""Makes a data folder with invented accounts, to try the program or to take pictures of it.

python3 tools/demo.py <folder> [width height] [more settings as JSON]

A setting with the value null is left out: {"interface": null} asks for the interface like the first start. Width and
height are the size of the classic window. The modern one has `modern_window_size`.
"""

import colorsys
import json
import os
import sys

from PIL import Image, ImageDraw

ACCOUNTS = [
    ("NovaBuilder", "Main"), ("PixelFox_07", "Trading"), ("SkyRunner", ""), ("LunaCrafts", "Alt"),
    ("IronMaple", "Farm 1"), ("QuietStorm", "Farm 2"), ("BlueLantern", "Farm 3"), ("CosmicOtter", ""),
    ("RustyComet", "Old account"), ("MintCastle", ""), ("EchoValley", "Farm 4"), ("TinyDragon", ""),
    ("NeonHarbor", "Backup"), ("SolarPanda", ""),
]
PLUS = ["NovaBuilder", "MintCastle"]
PREMIUM = ["PixelFox_07", "QuietStorm"]
WITHOUT_COOKIE = ["RustyComet"]
GROUPS = {
    "Main": ["NovaBuilder", "MintCastle"],
    "Farm": ["IronMaple", "QuietStorm", "BlueLantern", "EchoValley"],
    "Trading": ["PixelFox_07"],
}
GAMES = [("2753915549", "Blox Fruits", ""), ("920587237", "Adopt Me!", ""), ("4924922222", "Brookhaven RP", "abc")]


def avatar(index):
    size = 96
    picture = Image.new("RGB", (size, size))
    draw = ImageDraw.Draw(picture)
    hue = index * 0.137 % 1
    top, bottom = colorsys.hsv_to_rgb(hue, 0.55, 0.75), colorsys.hsv_to_rgb((hue + 0.08) % 1, 0.45, 0.95)
    for y in range(size):
        part = y / (size - 1)
        color = tuple(int(255 * (a * (1 - part) + b * part)) for a, b in zip(top, bottom))
        draw.line([(0, y), (size, y)], fill=color)
    draw.ellipse((30, 20, 66, 56), fill=(250, 235, 215))
    draw.ellipse((16, 60, 80, 130), fill=(40, 44, 60))
    return picture


def main():
    folder = sys.argv[1]
    width, height = (int(number) for number in sys.argv[2:4] or (860, 560))
    more = json.loads(sys.argv[4]) if len(sys.argv) > 4 else {}
    os.makedirs(os.path.join(folder, "avatar_cache"), exist_ok=True)

    def save(name, value):
        with open(os.path.join(folder, name), "w", encoding="utf-8") as file:
            json.dump(value, file)

    accounts = {}
    for index, (name, note) in enumerate(ACCOUNTS):
        user_id = 1001 + index
        accounts[name] = {
            "username": name,
            "cookie": f"x{index}",
            "user_id": user_id,
            "note": note,
            "cookie_valid": name not in WITHOUT_COOKIE,
            "roblox_plus": name in PLUS,
            "roblox_premium": name in PREMIUM,
        }
        avatar(index).save(os.path.join(folder, "avatar_cache", f"{user_id}.png"))
    save("saved_accounts.json", {"accounts": accounts, "secure_settings": {}})
    save("encryption_config.json", {"setup_completed": True, "encryption_enabled": False})
    assignments = {name: group for group, names in GROUPS.items() for name in names}
    save("groups.json", {"groups": list(GROUPS), "assignments": assignments})
    save("recent_games.json", [{"place_id": i, "name": name, "private_server": server} for i, name, server in GAMES])
    settings = {
        "active_theme": "builtin:default",
        "theme_migration_version": 1,
        "main_window_size": [width, height],
        "last_place_id": GAMES[0][0],
        "presence_indicator": True,
        # Without it the program asks for it first.
        "interface": "Classic",
        **more,
    }
    save("ui_settings.json", {key: value for key, value in settings.items() if value is not None})


main()
