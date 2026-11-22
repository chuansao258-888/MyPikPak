"""Compose FE-01 evidence after Playwright captures the six fixed scenes."""

import json
from pathlib import Path

from PIL import Image, ImageDraw


ROOT = Path(__file__).resolve().parents[2]
LOCAL = ROOT / ".local"
CAPTURES = LOCAL / "fe01-screenshots"
REFERENCES = LOCAL / "fe01-figma-refs"
COMPARE = LOCAL / "fe01-compare"
SCENES = ("45-login", "306-grid", "229-list", "37-subdir", "980-grid", "980-list")
TOLERANCE = 2

# Fixed crops isolate the mark and wordmark from adjacent controls. The card
# crop moves with the approved +118 px login-card displacement.
LOGIN_CROPS = (
    ("顶栏 Logo", (18, 12, 54, 49), "blue", 0),
    ("顶栏字标", (60, 15, 149, 45), "ink", 0),
    ("卡内 Logo", (652, 243, 697, 288), "blue", 118),
    ("卡内字标", (702, 250, 791, 280), "ink", 118),
)
SIDEBAR_CROPS = (
    ("侧栏 Logo", (34, 35, 82, 83), "blue", 0),
    ("侧栏字标", (87, 45, 202, 81), "ink", 0),
)
COMPACT_LABELS = {
    "侧栏": "Sidebar", "顶栏": "Toolbar", "内容槽": "Content slot",
    "账号": "Account", "退出": "Sign out", "卡片": "Card",
    "缩略图": "Thumbnail", "列表面板": "Panel", "面板底边": "Panel bottom",
    "表头": "Header", "文件行": "Row",
}


def pixel_box(image, region, kind):
    x0, y0, x1, y1 = region
    points = []
    for y in range(y0, y1):
        for x in range(x0, x1):
            r, g, b = image.getpixel((x, y))
            blue = b - r >= 55 and b - g >= 14 and g - r >= 20
            ink = max(r, g, b) <= 90
            matches = blue if kind == "blue" else ink
            if matches:
                points.append((x, y))
    if not points:
        raise ValueError(f"No {kind} pixels in {region}")
    xs, ys = zip(*points)
    return min(xs), min(ys), max(xs) - min(xs) + 1, max(ys) - min(ys) + 1


def compact_reference(size, boxes):
    image = Image.new("RGB", size, "#f2f5fa")
    draw = ImageDraw.Draw(image)
    draw.text((92, 665), "Figma component formulas at 1 CSS px = 1 image px.", fill="#1a273b")
    draw.text((92, 680), "373:1932 / 378:3174 + FE-D09 | 980 x 700", fill="#1a273b")
    for item in sorted(boxes, key=lambda row: row["name"] != "内容槽"):
        x, y, w, h = item["adopted"]
        key, _, number = item["name"].partition(" ")
        label = f"{COMPACT_LABELS[key]} {number}".rstrip()
        ink = "#10616d" if key in ("表头", "缩略图", "文件行") else "#34579e"
        if key == "面板底边":
            draw.line((x, y, x + w - 1, y), fill="#9d4727")
            draw.text((x + 6, y + 6), f"{label} {y:.1f}", fill="#9d4727")
            continue
        draw.rectangle((x, y, x + w - 1, y + h - 1), outline=ink)
        if key in ("账号", "退出"):
            draw.text((x, y + h + 2), label, fill=ink)
            continue
        label_y = y - 15 if key == "列表面板" else y + (136 if key == "卡片" else 5)
        draw.text((x + 5, label_y), f"{label} ({x:.1f}, {y:.1f}, {w:.1f}, {h:.1f})", fill=ink)
    return image


def brand_boxes(scene, actual, reference):
    crops = LOGIN_CROPS if scene == "45-login" else SIDEBAR_CROPS
    for name, (x0, y0, x1, y1), kind, shift in crops:
        figma = pixel_box(reference, (x0, y0, x1, y1), kind)
        measured = pixel_box(actual, (x0, y0 + shift, x1, y1 + shift), kind)
        adopted = (figma[0], figma[1] + shift, figma[2], figma[3])
        yield {
            "name": f"{name} · 可见像素",
            "measured": measured,
            "adopted": adopted,
            "crop": f"卡内品牌裁剪纵移 {shift}" if shift else "Figma 原始像素",
        }


def markdown_row(scene, box):
    def formatted(values):
        return "`(" + ", ".join(f"{v:.2f}" if abs(v) >= 0.005 else "0.00" for v in values) + ")`"

    measured, adopted = box["measured"], box["adopted"]
    delta = [a - b for a, b in zip(measured, adopted)]
    return (
        f"| {scene} | {box['name']} | {formatted(measured)} | {formatted(adopted)} | "
        f"{formatted(delta)} | {box['crop']} |"
    )


def main():
    rows, images, invalid = [], [], []
    for scene in SCENES:
        capture = CAPTURES / f"geometry-{scene}"
        actual = Image.open(capture.with_suffix(".png")).convert("RGB")
        boxes = json.loads(capture.with_suffix(".json").read_text(encoding="utf-8"))["boxes"]
        if scene.startswith("980"):
            reference = compact_reference(actual.size, boxes)
        else:
            reference = Image.open(REFERENCES / f"figma-{scene}.png").convert("RGB")
            for result in brand_boxes(scene, actual, reference):
                line = markdown_row(scene, result)
                print(line)
                actual_box, adopted_box = result["measured"], result["adopted"]
                # Check both extents as well as x/y/width/height.
                axes = (*actual_box, actual_box[0] + actual_box[2], actual_box[1] + actual_box[3])
                target = (*adopted_box, adopted_box[0] + adopted_box[2], adopted_box[1] + adopted_box[3])
                if any(abs(a - b) > TOLERANCE for a, b in zip(axes, target)):
                    invalid.append(f"{scene} {result['name']}")
                boxes.append(result)
        if actual.size != reference.size:
            raise ValueError(f"{scene}: {actual.size} != {reference.size}")
        paired = Image.new("RGB", (2 * actual.width, actual.height))
        paired.paste(actual, (0, 0))
        paired.paste(reference, (actual.width, 0))
        images.append((scene, paired))
        rows.extend(markdown_row(scene, box) for box in boxes)
    if invalid:
        raise SystemExit("FE-01 pixel displacement exceeds 2 px: " + ", ".join(invalid))

    COMPARE.mkdir(parents=True, exist_ok=True)
    for scene, image in images:
        image.save(COMPARE / f"{scene}.png")
    record = ROOT / "docs/implementation/frontend-implementation.md"
    start = "<!-- fe01-deviation:start -->"
    end = "<!-- fe01-deviation:end -->"
    head, rest = record.read_text(encoding="utf-8").split(start, 1)
    _, tail = rest.split(end, 1)
    header = "| 场景 | 元素 | 实测 x/y/w/h | 采用 x/y/w/h | 差值 x/y/w/h | 裁剪项 |"
    table = "\n".join((start, header, "| --- | --- | --- | --- | --- | --- |", *rows, end))
    record.write_text(head + table + tail, encoding="utf-8")
    print(f"Generated {len(images)} comparison PNGs and {len(rows)} measurements.")


if __name__ == "__main__":
    main()
