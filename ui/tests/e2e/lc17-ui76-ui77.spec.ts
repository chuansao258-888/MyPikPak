// UI-76 / UI-77 / UI-78: the header of 影库 has no surface and nothing passes under it; the panel 刮削预览 covers what
// lies behind it and keeps its rows, actions and footer on one grid, at both window sizes.
import { expect, test, type Locator, type Page } from "@playwright/test";
import { applyAppearance, expectReadable, paintWallpaper } from "./helpers/appearance";
import { confirmScrapeOptions, openScrapePage, showCollectionTreeIfNeeded } from "./helpers/library";
import { importDemoWorks, openNav, shoot, signInAt } from "./helpers/lc15-pages";

const TRANSPARENCIES = [50, 100] as const;
const panelOf = (page: Page) => page.getByRole("complementary", { name: "刮削预览" });

async function openWorks(page: Page, width: number) {
  await signInAt(page, width, "library");
  await openNav(page, "影库");
  await importDemoWorks(page, width);
}

async function wallpapers(page: Page) {
  const own = await page.locator(".mp-wallpaper-img").getAttribute("src");
  return {
    default: own!,
    dark: await paintWallpaper(page, ["#6d4531", "#2c2a29"], "rgba(255, 255, 255, 0.35)"),
    light: await paintWallpaper(page, ["#f3e3d3", "#dfe9f2"], "rgba(90, 70, 50, 0.35)"),
  };
}

/** Largest difference of one colour channel between two pictures of the same place, without the `spare` pixels
 *  that differ most: the edge of a round corner is drawn anew by one pixel, a poster changes hundreds. */
async function difference(page: Page, pictures: [Buffer, Buffer], spare = 0) {
  return page.evaluate(async ({ urls, spare }) => {
    const [a, b] = await Promise.all(urls.map(async (url) => {
      const image = new Image();
      image.src = url;
      await image.decode();
      const canvas = document.createElement("canvas");
      canvas.width = image.width;
      canvas.height = image.height;
      const context = canvas.getContext("2d", { willReadFrequently: true })!;
      context.drawImage(image, 0, 0);
      return context.getImageData(0, 0, image.width, image.height).data;
    }));
    const found = new Array<number>(256).fill(0);
    for (let i = 0; i < a!.length; i += 4) found[Math.max(...[0, 1, 2].map((k) => Math.abs(a![i + k]! - b![i + k]!)))]! += 1;
    let most = 255;
    for (let left = spare; most > 0 && found[most]! <= left; most -= 1) left -= found[most]!;
    return most;
  }, { urls: pictures.map((picture) => `data:image/png;base64,${picture.toString("base64")}`), spare });
}

/** `inset` leaves out the round corners, where the page itself is seen. */
async function pictureOf(page: Page, target: Locator, inset = 0) {
  const { x, y, width, height } = (await target.boundingBox())!;
  return page.screenshot({ clip: { x: x + inset, y: y + inset, width: width - 2 * inset, height: height - 2 * inset }, animations: "disabled" });
}

/** Scrapes the given works together, from the menu of the wall. */
async function scrapeFromWall(page: Page, ids: readonly string[]) {
  const poster = (id: string) => page.locator(`.mp-work-poster-wall [data-work-id="${id}"] button.mp-work-poster`);
  for (const id of ids) {
    await poster(id).scrollIntoViewIfNeeded();
    await poster(id).click({ modifiers: ["Control"] });
  }
  await poster(ids.at(-1)!).click({ button: "right" });
  await page.getByRole("menuitem", { name: "刮削", exact: true }).click();
}

/** LIB-B76: one work has its small panel. */
async function scrapeWork(page: Page, id: string) {
  await scrapeFromWall(page, [id]);
  await expect(panelOf(page).getByText("1 / 1", { exact: true })).toBeVisible();
}

/** SCT-7: many works are read on the page 刮削. */
async function scrapeWorks(page: Page, ids: readonly string[]) {
  await scrapeFromWall(page, ids);
  await confirmScrapeOptions(page);
  const scrape = await openScrapePage(page);
  await expect(page.getByRole("region", { name: "查找进度" }).getByText(`查找完成 ${ids.length} / ${ids.length}`, { exact: true })).toBeVisible();
  return scrape;
}

const box = async (target: Locator) => {
  const rect = (await target.boundingBox())!;
  return { left: rect.x, right: rect.x + rect.width, top: rect.y, bottom: rect.y + rect.height, middle: rect.y + rect.height / 2 };
};
const near = (a: number, b: number, what: string, room = 1) => expect(Math.abs(a - b), `${what}: ${a} and ${b}`).toBeLessThanOrEqual(room);

for (const width of [1440, 980]) {
  test(`ui76 nothing passes under the header of 影库 at ${width}`, async ({ page }) => {
    test.setTimeout(120_000);
    await openWorks(page, width);
    const header = page.locator(".mp-library-sticky");
    const scroller = page.locator(".mp-library-panel");
    const scrollTo = async (top: number) => {
      await scroller.evaluate((node, value) => { node.scrollTop = value; }, top);
      await expect(scroller).toHaveAttribute("data-scrolled", String(top > 0));
      await page.waitForTimeout(150);
    };
    await scrollTo(400);
    for (const [name, src] of Object.entries(await wallpapers(page))) {
      for (const transparency of TRANSPARENCIES) {
        const where = `${name} transparency=${transparency}`;
        await applyAppearance(page, src, 100, transparency);
        await scrollTo(0);
        const rest = await pictureOf(page, header);
        expect(await scroller.evaluate((node) => getComputedStyle(node).maskImage), `${where} at rest`).toBe("none");
        await scrollTo(400);
        expect(await difference(page, [rest, await pictureOf(page, header)], 4), where).toBeLessThanOrEqual(3);
        expect(await header.evaluate((node) => [node, ...node.querySelectorAll(".mp-library-sticky-inner")].map((element) => {
          const style = getComputedStyle(element);
          return [style.backgroundColor, style.backgroundImage, style.backdropFilter, style.boxShadow].join(" ");
        })), where).toEqual(Array(2).fill("rgba(0, 0, 0, 0) none none none"));
        await shoot(page, `ui76-scrolled-${name}-t${transparency}-${width}.png`);
      }
    }
    // The row that leaves is cut where the header ends.
    const edge = (await box(header)).bottom;
    near((await box(scroller)).top, edge, "scroller and header");
    await scroller.evaluate((node) => {
      const posters = [...node.querySelectorAll<HTMLElement>(".mp-work-poster-wall .mp-work-poster")];
      const cut = posters.find((poster) => poster.getBoundingClientRect().top > node.getBoundingClientRect().top + 40)!;
      node.scrollTop += cut.getBoundingClientRect().top - node.getBoundingClientRect().top + 60;
    });
    await page.waitForTimeout(150);
    const cut = await page.evaluate((y) => [...document.querySelectorAll(".mp-work-poster-wall .mp-work-poster")]
      .filter((poster) => poster.getBoundingClientRect().top < y - 20 && poster.getBoundingClientRect().bottom > y + 20)
      .map((poster) => {
        const x = poster.getBoundingClientRect().left + 40;
        return [poster.contains(document.elementFromPoint(x, y - 6)), poster.contains(document.elementFromPoint(x, y + 6))];
      }), edge);
    expect(cut.length).toBeGreaterThan(0);
    expect(cut).toEqual(cut.map(() => [false, true]));
  });

  test(`ui78 every page of 影库 starts at one left edge at ${width}`, async ({ page }) => {
    await openWorks(page, width);
    const header = page.locator(".mp-library-sticky");
    const scroller = page.locator(".mp-library-panel");
    const sameEdge = async (what: Record<string, Locator>) => {
      const title = await header.locator(".mp-page-title").evaluate((node) => {
        const range = document.createRange();
        range.selectNodeContents(node);
        return range.getBoundingClientRect().left;
      });
      for (const [name, target] of Object.entries(what)) near((await box(target.first())).left, title, name);
      expect(await scroller.evaluate((node) => node.scrollWidth - node.clientWidth), "sideways overflow").toBe(0);
      const window = await box(page.locator(".mp-library-page"));
      expect(window.right).toBeLessThanOrEqual(width);
    };
    const back = page.locator(".mp-back-btn:visible");
    const cover = page.locator(".mp-work-poster-wall .mp-work-poster-frame");
    await sameEdge({ "counts line": header.locator(".mp-page-meta"), heading: page.locator(".mp-library-shelf h2"), cover });
    await expect(back).toHaveCount(0);

    await header.locator(".mp-segmented").getByRole("button", { name: "演员", exact: true }).click();
    const performer = page.getByRole("option");
    await sameEdge({ performer });
    await performer.first().dblclick();
    await expect(page.locator(".mp-lib-entity-header h1")).toBeVisible();
    await sameEdge({ back, "performer photo": page.locator(".mp-lib-entity-header .mp-lib-avatar"), cover });
    const row = await box(back);

    // UI-82: 8 px from the button to the first letter, not to the padding around it.
    const firstLetter = () => page.locator(".mp-work-route-bar:visible nav").evaluate((node) => {
      const range = document.createRange();
      range.selectNodeContents(document.createTreeWalker(node, NodeFilter.SHOW_TEXT).nextNode()!);
      return range.getBoundingClientRect().left;
    });
    near(await firstLetter() - (await box(back)).right, 8, "back button to the path");

    await cover.first().dblclick();
    await expect(page.locator(".mp-work-heading h1")).toBeVisible();
    near(await firstLetter() - (await box(back)).right, 8, "back button to the path of a work");
    const path = page.locator(".mp-lib-trail");
    const oneLine = (await path.boundingBox())!.height;
    await path.evaluate((node) => {
      for (const crumb of node.querySelectorAll("button, .mp-lib-trail-current")) crumb.textContent = "很长的名字".repeat(20);
    });
    expect((await path.boundingBox())!.height, "a long path stays on one line").toBe(oneLine);
    const crumbs = await path.locator("button, .mp-lib-trail-current").evaluateAll((nodes) => nodes.map((node) => ({
      top: Math.round(node.getBoundingClientRect().top + node.getBoundingClientRect().height / 2),
      dots: node.scrollWidth > node.clientWidth && getComputedStyle(node).textOverflow === "ellipsis",
    })));
    for (const crumb of crumbs) {
      near(crumb.top, crumbs[0]!.top, "crumbs on one line");
      expect(crumb.dots).toBe(true);
    }
    expect((await box(path)).right).toBeLessThanOrEqual((await box(scroller)).right);
    await sameEdge({ back, "work page": page.locator(".mp-work-page"), heading: scroller.locator("h2") });
    near((await box(back)).top, row.top, "the path row stays where it is");
    await back.click();
    await expect(page.locator(".mp-lib-entity-header h1")).toBeVisible();

    await header.locator(".mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
    await expect(page.locator(".mp-collection-breadcrumb")).toBeVisible();
    await expect(back).toHaveCount(0);
    if (width > 1024) near(await firstLetter(), (await box(page.locator(".mp-work-route-bar:visible"))).left, "without a back button the path starts at the edge");
    await page.locator(".mp-collection-overview-card").first().dblclick();
    await expect(back).toBeVisible();
    const before = width > 1024 ? back : page.locator(".mp-work-route-bar:visible > :nth-last-child(2)");
    near(await firstLetter() - (await box(before)).right, 8, "to the path of a collection");
  });

  test(`ui83_the_parts_of_a_work_page_stand_apart at ${width}`, async ({ page }) => {
    await openWorks(page, width);
    const header = page.locator(".mp-library-sticky");
    const bar = page.locator(".mp-work-route-bar:visible");
    const gap = async (above: Locator, below: Locator) => (await box(below)).top - (await box(above)).bottom;
    const underPath = async (next: Locator, what: string) => {
      await expect(next).toBeVisible();
      near(await gap(bar, next), 16, what, 0.5);
    };
    const openWork = async (id: string) => {
      await page.locator(`.mp-work-poster-wall [data-work-id="${id}"] button.mp-work-poster`).dblclick();
      await expect(page.locator(".mp-work-heading h1")).toBeVisible();
      await expect(page.locator(".mp-lib-meta dt").first()).toBeVisible();
    };
    const cover = page.locator(".mp-work-cover");
    const actions = page.locator(".mp-work-actions");
    const line = page.locator(".mp-work-resume");

    await openWork("lib-work-39");
    // LC-91: with a path there is no line for the count.
    await expect(header.locator(".mp-page-meta")).toHaveCount(0);
    near(await gap(header.locator(".mp-content-title-row"), bar), 16, "title row to path row", 0.5);
    await underPath(cover, "path row to cover");
    const rows = await page.locator(".mp-lib-meta").evaluate((list) => {
      const boxes = [...list.querySelectorAll(":scope > dt")].map((term) => [term.getBoundingClientRect(), term.nextElementSibling!.getBoundingClientRect()]);
      return boxes.slice(1).map((pair, i) => Math.min(...pair.map((b) => b.top)) - Math.max(...boxes[i]!.map((b) => b.bottom)));
    });
    expect(rows.length).toBeGreaterThan(8);
    for (const room of rows.slice(0, -1)) near(room, 6, "between two rows of the details", 0.5);
    near(rows.at(-1)!, 8, "before the tags", 0.5);
    const tags = await page.locator(".mp-lib-tags").evaluate((list) => {
      const lines: { top: number; bottom: number }[] = [];
      for (const b of [...list.children].map((child) => child.getBoundingClientRect()).filter((b) => b.height > 0).sort((a, b) => a.top - b.top)) {
        const last = lines.at(-1);
        if (last && b.top < last.bottom) last.bottom = Math.max(last.bottom, b.bottom);
        else lines.push({ top: b.top, bottom: b.bottom });
      }
      const label = list.closest("dd")!.previousElementSibling!.getBoundingClientRect();
      return { gaps: lines.slice(1).map((l, i) => l.top - lines[i]!.bottom), labelOnFirstLine: label.bottom <= lines[0]!.bottom };
    });
    expect(tags.gaps.length, "the tags wrap").toBeGreaterThan(0);
    for (const room of tags.gaps) near(room, 7, "between two lines of tags", 1);
    expect(tags.labelOnFirstLine).toBe(true);
    near(await gap(page.locator(".mp-lib-meta"), actions), 16, "tags to buttons", 0.5);
    near(await gap(actions, line), 8, "buttons to the line below", 0.5);
    await page.locator(".mp-back-btn:visible").click();

    await openWork("lib-work-40");
    const card = page.locator(".mp-work-heading .mp-scrape-incomplete");
    expect(await gap(page.locator(".mp-work-facts"), card), "the card for unfinished writes stands under the title").toBeGreaterThanOrEqual(11.5);
    expect(await gap(card, page.locator(".mp-lib-meta")), "the details below the card").toBeGreaterThanOrEqual(11.5);
    await page.locator(".mp-library-panel").evaluate((panel) => { panel.scrollTop = panel.scrollHeight; });
    expect(await gap(page.locator(".mp-work-reel").last(), page.locator(".mp-bubble-ball")), "the last video ends above the ball").toBeGreaterThanOrEqual(0);
    await page.locator(".mp-back-btn:visible").click();

    await header.locator(".mp-segmented").getByRole("button", { name: "演员", exact: true }).click();
    await page.getByRole("option").first().dblclick();
    await underPath(page.locator(".mp-lib-entity-header .mp-lib-avatar"), "path row to a performer");

    await header.locator(".mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
    await page.locator(".mp-collection-overview-card").first().dblclick();
    await underPath(page.locator(".mp-cinema-title"), "path row to a 片单");
    await page.locator(".mp-collections .mp-work-poster").first().dblclick();
    await underPath(cover, "path row to the cover of a work in 片单");
    const buttons = await actions.getByRole("button").evaluateAll((all) => all.map((button) => { const b = button.getBoundingClientRect(); return b.top + b.height / 2; }));
    expect(buttons.length).toBe(4);
    expect(Math.max(...buttons) - Math.min(...buttons), "the buttons of a work in 片单 stand in one row").toBeLessThan(2);
  });

  test(`ui82 the scroll keys move the wall after a change of segment at ${width}`, async ({ page }) => {
    await openWorks(page, width);
    const segment = (name: string) => page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name, exact: true });
    const scroller = page.locator(".mp-library-panel");
    await segment("演员").click();
    await expect(scroller).toBeFocused();
    await segment("作品").click();
    await expect(scroller).toBeFocused();
    await expect(page.locator(".mp-work-poster-wall .mp-work-poster").first()).toBeVisible();
    const top = () => scroller.evaluate((node) => node.scrollTop);
    const start = await top();
    for (const [key, moves] of [["PageDown", true], ["Home", false], ["End", true], ["Home", false], ["Space", true], ["Home", false], ["ArrowDown", true]] as const) {
      await page.keyboard.press(key);
      if (moves) await expect.poll(top, { message: key }).toBeGreaterThan(start);
      else await expect.poll(top, { message: key }).toBe(0);
    }
  });

  test(`ui79 写入未完成 is one card with its buttons in one row at ${width}`, async ({ page }) => {
    await openWorks(page, width);
    await page.locator(".mp-work-poster-wall button.mp-work-poster").first().dblclick();
    const card = page.locator(".mp-work-heading .mp-scrape-incomplete");
    await expect(card).toBeVisible();
    await expect(card.locator(".mp-notice-card")).toHaveCount(0);
    const [frame, heading, text, view, retry, discard] = await Promise.all([
      card, card.locator("strong"), card.locator("p"), card.getByRole("button", { name: "查看空间" }),
      card.getByRole("button", { name: "重试" }), card.getByRole("button", { name: "放弃" }),
    ].map(box));
    expect(text!.top).toBeGreaterThanOrEqual(heading!.bottom - 1);
    near(text!.left - frame!.left, frame!.right - text!.right, "the text has the whole width");
    expect(view!.top).toBeGreaterThanOrEqual(text!.bottom);
    near(view!.left, text!.left, "the buttons start under the text");
    for (const button of [retry!, discard!]) near(button.middle, view!.middle, "one row of buttons");
    expect(view!.right).toBeLessThan(retry!.left);
    expect(retry!.right).toBeLessThanOrEqual(discard!.left + 1);
    for (const [name, src] of Object.entries(await wallpapers(page))) {
      for (const transparency of TRANSPARENCIES) {
        await applyAppearance(page, src, 100, transparency);
        await expectReadable(page, [".mp-work-heading .mp-scrape-incomplete"], `${name} transparency=${transparency}`);
        await shoot(page, `ui79-${name}-t${transparency}-${width}.png`);
      }
    }
  });

  test(`ui77 nothing behind the scrape panel is readable through it at ${width}`, async ({ page }) => {
    test.setTimeout(120_000);
    await openWorks(page, width);
    await page.locator('.mp-work-poster-wall [data-work-id="lib-work-36"] button.mp-work-poster').dblclick();
    await expect(page.locator(".mp-work-heading h1")).toBeVisible();
    await page.getByRole("button", { name: "更多", exact: true }).click();
    await page.getByRole("menuitem", { name: /刮削$/ }).click();
    const panel = panelOf(page);
    await expect(panel.locator(".mp-scrape-reason")).toBeVisible();
    for (const [name, src] of Object.entries(await wallpapers(page))) {
      for (const transparency of TRANSPARENCIES) {
        const where = `${name} transparency=${transparency}`;
        await applyAppearance(page, src, 100, transparency);
        await expectReadable(page, [".mp-scrape-panel h2", ".mp-scrape-title", ".mp-scrape-badge", ".mp-scrape-reason", ".mp-scrape-panel .mp-btn"], where);
        await shoot(page, `ui77-work-${name}-t${transparency}-${width}.png`);

        // The empty panel, with the texts of the page behind it and without them.
        const empty = await page.addStyleTag({ content: ".mp-scrape-panel > * { visibility: hidden !important; }" });
        const over = await pictureOf(page, panel, 20);
        const bare = await page.addStyleTag({ content: ".mp-library-page * { -webkit-text-fill-color: transparent !important; text-shadow: none !important; }" });
        const without = await pictureOf(page, panel, 20);
        expect(await difference(page, [over, without]), where).toBeLessThanOrEqual(6);
        for (const style of [empty, bare]) await style.evaluate((node) => (node as Element).remove());
        const [blur, cover] = await panel.evaluate((node) => {
          const style = getComputedStyle(node);
          return [Number(/blur\(([\d.]+)px\)/.exec(style.backdropFilter)?.[1] ?? 0), Number(/[\d.]+(?=\))/.exec(style.backgroundColor)![0])];
        });
        expect(blur, where).toBeGreaterThanOrEqual(20);
        expect(cover, where).toBeGreaterThanOrEqual(0.8);
      }
    }
    // The glass can only blur the wallpaper when no parent of the panel has a filter of its own.
    expect(await panel.evaluate((node) => {
      const filters = [];
      for (let parent = node.parentElement; parent; parent = parent.parentElement) filters.push(getComputedStyle(parent).backdropFilter);
      return filters.filter((value) => value !== "none");
    })).toEqual([]);
    const scrim = page.locator(".mp-scrape-scrim");
    expect(await scrim.evaluate((node) => { const style = getComputedStyle(node); return [style.backgroundColor, style.backdropFilter]; }))
      .toEqual(["rgba(0, 0, 0, 0)", "none"]);

    await page.locator("html").evaluate((node) => node.setAttribute("data-reduced-transparency", "true"));
    expect(await panel.evaluate((node) => { const style = getComputedStyle(node); return [style.backgroundColor, style.backdropFilter]; }))
      .toEqual(["rgb(255, 255, 255)", "none"]);
    await page.locator("html").evaluate((node) => node.removeAttribute("data-reduced-transparency"));

    // It leaves with its page, and the transfer ball comes back; a click beside it closes it.
    await openNav(page, "全部文件");
    await expect(panel).toHaveCount(0);
    await expect(page.locator(".mp-bubble-ball")).toBeVisible();
    await openNav(page, "影库");
    await expect(panel).toBeVisible();
    await expect(page.locator(".mp-bubble-ball")).toBeHidden();
    await scrim.click({ position: { x: 20, y: 20 } });
    await expect(panel).toHaveCount(0);
  });

  test(`ui77 one failure has its own 重试 and only 关闭 below at ${width}`, async ({ page }) => {
    await openWorks(page, width);
    await scrapeWork(page, "lib-work-36");
    const panel = panelOf(page);
    // LIB-B76: the unfinished write of another work does not stand here.
    await expect(panel.locator(".mp-scrape-incomplete")).toHaveCount(0);
    const row = panel.locator(".mp-scrape-row");
    await expect(row).toHaveCount(1);
    await expect(panel.getByRole("checkbox")).toHaveCount(0);
    await expect(panel.getByRole("button", { name: "全部重试" })).toHaveCount(0);
    await expect(panel.locator("footer")).toHaveText("关闭");
    const [line, poster, title, badge, why, retry, close] = await Promise.all([
      row, row.locator(".mp-scrape-poster"), row.locator(".mp-scrape-title"), row.locator(".mp-scrape-badge"),
      row.locator(".mp-scrape-reason"), row.getByRole("button", { name: "重试" }), panel.locator("footer button"),
    ].map(box));
    expect(title!.left).toBeGreaterThan(poster!.right);
    near(badge!.left, title!.left, "badge under the title");
    expect(badge!.top).toBeGreaterThanOrEqual(title!.bottom - 1);
    expect(why!.left).toBeGreaterThan(badge!.right);
    near(why!.middle, badge!.middle, "reason beside the badge");
    near(retry!.middle, line!.middle, "重试 on the middle of the row");
    near(retry!.right, line!.right, "重试 at the edge of the row");
    near(close!.right, retry!.right, "关闭 below 重试");
    await shoot(page, `ui77-one-failure-${width}.png`);
  });

  test(`ui77 three failures beside two matches share one grid at ${width}`, async ({ page }) => {
    await openWorks(page, width);
    const scrape = await scrapeWorks(page, ["lib-work-36", "lib-work-35", "lib-work-34", "lib-work-29", "lib-work-22"]);
    const unfinished = scrape.locator('[data-task-id="lib-work-40"]');
    await unfinished.getByRole("button", { name: "放弃", exact: true }).click();
    await expect(unfinished).toHaveCount(0);
    // The second work with a number has two candidates; choosing one makes it a match.
    await scrape.getByRole("button", { name: "选择作品", exact: true }).click();
    const candidates = page.getByRole("dialog", { name: /有 2 部作品，选哪部？/ });
    await candidates.getByRole("radio", { name: /特别版/ }).click();
    await candidates.getByRole("button", { name: "用这部" }).click();
    await expect(scrape.locator('.mp-task-row[data-state="matched"]')).toHaveCount(2);
    const card = page.getByRole("region", { name: "查找进度" });
    await expect(card.getByRole("button", { name: "写入云盘（2）", exact: true })).toBeEnabled();

    const rows = scrape.locator(".mp-task-row");
    await expect(rows).toHaveCount(5);
    const edge = (await box(rows.first())).right;
    const grid = await rows.evaluateAll((nodes) => nodes.map((node) => ({
      title: node.querySelector(".mp-task-name")!.getBoundingClientRect().left,
      meta: node.querySelector(".mp-task-meta")!.getBoundingClientRect().left,
      leaveOut: Boolean(node.querySelector('button[aria-label="不写入"]')),
      retry: [...node.querySelectorAll("button")].find((button) => button.textContent?.trim() === "重试") !== undefined,
      action: node.querySelector(".mp-task-actions button:last-of-type")!.getBoundingClientRect().right,
    })));
    expect(grid.some((row) => row.leaveOut) && grid.some((row) => row.retry)).toBe(true);
    for (const row of grid) {
      near(row.title, grid[0]!.title, "titles start together");
      near(row.meta, row.title, "details under the title");
      expect(row.retry, "a row has either 不写入 or 重试").toBe(!row.leaveOut);
      near(row.action, grid[0]!.action, "the actions end together");
      expect(row.action).toBeLessThanOrEqual(edge);
    }
    const lines = scrape.locator(".mp-scrape-page-lines");
    await expect(lines).toContainText("3 部失败");
    const all = await box(lines.getByRole("button", { name: "全部重试", exact: true }));
    expect(all.right).toBeLessThanOrEqual(edge + 1);
    expect(all.bottom).toBeLessThanOrEqual((await box(scrape.locator(".mp-task-list"))).top);

    const [cover, subtitles, discard, commit] = await Promise.all([
      card.locator(".mp-checkbox", { hasText: "覆盖已有封面" }), card.locator(".mp-checkbox", { hasText: "同时下载字幕" }),
      card.getByRole("button", { name: "放弃结果", exact: true }), card.getByRole("button", { name: "写入云盘（2）", exact: true }),
    ].map(box));
    near(cover!.middle, subtitles!.middle, "options on one line");
    expect(commit!.bottom).toBeLessThanOrEqual(cover!.top);
    near(discard!.middle, commit!.middle, "buttons on one line");
    expect(discard!.right).toBeLessThan(commit!.left);
    expect(commit!.right).toBeLessThanOrEqual(edge + 1);
    await shoot(page, `ui77-three-failures-${width}.png`);
  });

  test(`ui77 a look-up of failures offers nothing to write at ${width}`, async ({ page }) => {
    await openWorks(page, width);
    const scrape = await scrapeWorks(page, ["lib-work-36", "lib-work-29", "lib-work-22"]);
    const rows = scrape.locator('.mp-task-row:not([data-task-id="lib-work-40"])');
    await expect(rows).toHaveCount(3);
    await expect(scrape.getByRole("button", { name: "不写入", exact: true })).toHaveCount(0);
    const lines = scrape.locator(".mp-scrape-page-lines");
    await expect(lines).toContainText("3 部失败");
    await expect(page.getByRole("region", { name: "查找进度" }).getByRole("button", { name: "写入云盘（0）", exact: true })).toBeDisabled();
    const edge = (await box(rows.first())).right;
    expect((await box(lines.getByRole("button", { name: "全部重试", exact: true }))).right).toBeLessThanOrEqual(edge + 1);
    // The titles stand directly beside the tiles.
    const [tile, title] = [await box(rows.first().locator(".mp-task-tile")), await box(rows.first().locator(".mp-task-name"))];
    expect(title.left - tile.right).toBeLessThanOrEqual(16);
    await shoot(page, `ui77-all-failed-${width}.png`);
  });
}

test("ui77 the tree of 片单 as a drawer covers the list below it", async ({ page }) => {
  await signInAt(page, 980, "library");
  await openNav(page, "影库");
  await page.locator(".mp-library-sticky .mp-segmented").getByRole("button", { name: "片单", exact: true }).click();
  await showCollectionTreeIfNeeded(page, 980);
  const drawer = page.locator(".mp-collections-sidebar");
  await expect(drawer).toBeVisible();
  for (const [name, src] of Object.entries(await wallpapers(page))) {
    for (const transparency of TRANSPARENCIES) {
      const where = `${name} transparency=${transparency}`;
      await applyAppearance(page, src, 100, transparency);
      expect(await drawer.evaluate((node) => getComputedStyle(node).backgroundColor), where).toMatch(/^rgb\(/);
      await expectReadable(page, [".mp-collections-sidebar-head > span:first-child", ".mp-collection-tree-name"], where);
      await shoot(page, `ui77-tree-${name}-t${transparency}-980.png`);
    }
  }
});
