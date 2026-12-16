# Writes test station packs (RADIO.md "Station packs") into a radio folder:
# each a coloured, numbered logo, three short tone tracks (a different
# pitch per station, so they are told apart by ear) and its station.json.
#
#   python make_test_packs.py <radio folder> [count]
#
# Folders are named "Test NN <colour>"; delete them to remove the packs.
import json, math, os, struct, sys, wave
from PIL import Image, ImageDraw, ImageFont

COLOURS = [("Red", (200, 40, 40)), ("Green", (40, 160, 70)), ("Blue", (40, 80, 200)), ("Gold", (210, 160, 30)),
           ("Purple", (130, 50, 170)), ("Teal", (30, 150, 150)), ("Orange", (230, 110, 20)), ("Grey", (110, 110, 110))]
RATE = 44100

def tone(path, freqs, seconds):
    """A 16-bit stereo arpeggio of `freqs`, each note a quarter second, with soft edges."""
    frames = bytearray()
    note = int(RATE * 0.25)
    for i in range(int(RATE * seconds)):
        f = freqs[(i // note) % len(freqs)]
        k = i % note
        env = min(1.0, k / 400, (note - k) / 400)
        v = int(0.25 * env * 32767 * math.sin(2 * math.pi * f * i / RATE))
        frames += struct.pack("<hh", v, v)
    with wave.open(path, "wb") as w:
        w.setnchannels(2); w.setsampwidth(2); w.setframerate(RATE); w.writeframes(bytes(frames))

def logo(path, n, name, rgb):
    img = Image.new("RGBA", (512, 512), rgb + (255,))
    d = ImageDraw.Draw(img)
    d.ellipse((40, 40, 472, 472), outline=(255, 255, 255, 255), width=18)
    try:
        big, small = ImageFont.truetype("arialbd.ttf", 220), ImageFont.truetype("arialbd.ttf", 56)
    except OSError:
        big = small = ImageFont.load_default()
    d.text((256, 230), str(n), fill="white", font=big, anchor="mm")
    d.text((256, 390), name.upper(), fill="white", font=small, anchor="mm")
    img.save(path)

def main():
    radio = sys.argv[1]
    count = int(sys.argv[2]) if len(sys.argv) > 2 else 3
    for n in range(1, count + 1):
        cname, rgb = COLOURS[(n - 1) % len(COLOURS)]
        folder = os.path.join(radio, f"Test {n:02} {cname}")
        os.makedirs(os.path.join(folder, "tracks"), exist_ok=True)
        base = 220 * 2 ** ((n - 1) / 12 * 2)  # two semitones higher per station
        tracks = []
        for t, chord in enumerate([(1, 5 / 4, 3 / 2), (1, 6 / 5, 3 / 2), (1, 4 / 3, 5 / 3)], start=1):
            file = f"tracks/{t:02}.wav"
            tone(os.path.join(folder, file), [base * c for c in chord], 20)
            tracks.append({"file": file, "title": f"Tone {t}", "artist": f"Test {n}", "seconds": 20.0})
        logo(os.path.join(folder, "logo.png"), n, cname, rgb)
        station = {"format": 1, "name": f"Test {n} {cname}", "logo": "logo.png", "volume": 0.8, "tracks": tracks}
        with open(os.path.join(folder, "station.json"), "w", encoding="utf-8") as f:
            json.dump(station, f, indent=2)
        print("wrote", folder)

main()
