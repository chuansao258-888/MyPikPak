# Changelog

All notable changes to MyPikPak (the Rust client) are documented here. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions match the [GitHub releases](https://github.com/chuansao258-888/MyPikPak/releases).

简体中文：[CHANGELOG.zh-CN.md](CHANGELOG.zh-CN.md)

## [0.13.0-beta.3] - 2027-01-02

### Added

- **Scraping many works asks first.** With several works chosen, or with "scrape all unscraped", a small window asks whether to replace existing covers, download subtitles, and write to the drive as soon as a work is found. Writing by itself takes only works with a single match, is off at first and remembers your choice.
- **One notice at the end of such a run** says how many works were written, wait for your choice or were not found. "Choose" leads to the works that wait. With writing by itself switched on, a work is written as soon as you have chosen.
- **AI subtitles.** "AI 翻译" under "Subtitles" in the player listens to a film and translates it into one of six languages while you watch. Everything runs on this computer; sound and lines never leave it. The finished subtitle is stored beside the video and loads by itself the next time.
- The models are downloaded once (about 7 GB). Those you already have are found, or you choose your own. They can be deleted in the settings.
- **Command line.** `mypikpak` controls the app from a terminal, script or AI agent without a window: find, tidy up, upload, download, offline tasks, shares, unpacking, collections, library, scraping and AI subtitles. `--dry-run` shows every change first; deleting only moves to the trash and asks before. Off at first: 设置 → 基本 → 允许命令行控制.

### Fixed

- Scrolling right after a return to "Recently added" or "Starred" is no longer pulled back to the old place.
- A subtitle that was just downloaded is there when the player opens for the first time, and one that is found while a video plays appears by itself. It never replaces a subtitle you chose.
- The cards of series and studios show real covers only, without half-transparent frames over them.
- With a transparent look, the text of lists stays readable on a wallpaper with light and dark parts.
- A question without further text has the normal gap between its title and its buttons.

### Live checks

You confirmed the other items of beta.2, so only these ten are left. The stable 0.13.0 follows only when all are confirmed.

1. **Scrolling.** Scroll down in "Recently added", go to another page and back, and turn the wheel at once: the list keeps going down. Without the wheel it stands where it was.
2. **Subtitles.** Find a subtitle for a work that has none and play it as soon as the notice says it was found: the subtitle is there the first time.
3. **Series and studios.** Open "Series" in the library: a series with one or two works shows one or two whole covers and no white frames.
4. **Lists.** With your own wallpaper and the transparency at 100, switch to the list view: names, sizes and times are readable.
5. **Questions.** Clear the search history: there is a gap between the title and the buttons.
6. **Scraping many works.** Choose several works and press "Scrape": the options come first. Switch on writing by itself and start: works that are found are written, and one notice comes at the end. If some wait for a choice, press "Choose"; after your choice the work is written.
7. **AI subtitles.** Play a film without subtitles and press "Subtitles" → "AI 翻译" → "开始翻译". The first time it asks before it downloads the models. Lines then appear while you watch, at the right time. At the end a subtitle file lies beside the video and loads when you open the film again. If it takes the film for another language, choose the spoken language yourself and start again.
8. **Stop and go on.** Press "停止" halfway, close the player, open it again and press "继续翻译": it goes on where it stopped and the earlier lines are still there.
9. **Command line, looking.** Switch it on in the settings and type `mypikpak status` and `mypikpak ls /` in a terminal: the answer comes without a window. With the switch off, the command says so.
10. **Command line, changing.** In a new test folder, upload, rename and move a small file by command, then move it to the trash with `mypikpak rm`: it asks first. With `--dry-run` it only shows what would happen and the drive stays as it is.

## [0.13.0-beta.2] - 2026-12-30

### Fixed

- Files dropped into the window are never lost, and they go to the folder that was open when you let go, also when you switch pages at once. A notice appears immediately while the content is being read.
- A new share with an end date is no longer listed as expired.
- With a transparent look, the headings of the tags, the names on the cards and "Keep rules" stay readable on any wallpaper.
- Searching for duplicates in a folder always searches again, never shows the result of another folder, and "Undo" brings the groups back at once.
- Thumbnails no longer fade in again every time you return to a page.
- The question before extracting closes when nothing is chosen any more.
- Saving your own share now says that it is your own share.

### Live checks

Please try each item on a real account and report on each one. The stable 0.13.0 follows only when all are confirmed. Items 2, 3, 5, 7, 8 and 13 are the places this version repairs.

1. **A copied share link.** Copy a share link with a password in the browser: the small window opens at once and has a button in the taskbar. Press "Save": it closes at once, a notice tells the result later, and the files are in the folder you chose.
2. **Files of a share.** Without saving, enter a folder of a share and open a picture and a video. Share one of your own files for 7 days: "My shares" shows the days that are left, not "expired".
3. **Upload folders.** Upload a folder with several files and open it to see the progress of each file. Pause it: the next one in line starts at once. Then drop a folder into the window and go to the transfer page at once: the files still go to the folder that was open when you let go.
4. **No waiting windows.** Make a folder, rename, pack and add a link: the window closes at once and a notice tells the result. Let one fail on purpose (a name that is taken) and press "View": the window returns with what you entered.
5. **Duplicates.** Search a small folder: the result comes quickly. Move any number of copies to the trash; the page tells you first when none would stay. While the whole drive is searched, go to another page or press stop. After a clean-up press "Undo": the copies are back in the list at once.
6. **Extracting many files.** Choose more than 100 files of an archive: all of them arrive in the target folder.
7. **A fresh archive.** Open an archive right after its upload: it opens, or the page says that the server is still preparing it. Extracting shows a percentage. Choose files, press "Extract", then clear the choice with Esc: the question closes too.
8. **Transparent look.** With your own wallpaper, set the transparency to 100: the edges of the sidebar, dialogs, notices and the ball are soft, text buttons on cards, lists and dialogs are blue, and all text is readable.
9. **Ball and settings.** After a restart, press the ball, the settings and "add to collection" for the first time: each window opens at once without a flash.
10. **Notifications.** Minimise the window and let several uploads or downloads end: one notification with the right numbers.
11. **Tags and works.** One tag has one name in the library, works in several parts play in order, and the page of a work refreshes when a subtitle is found.
12. **Wallpaper.** Right-click a picture in the drive and make it the wallpaper.
13. **Back to the same place.** Scroll down in All files, go to the transfer page and back: the list stands where it was, and the thumbnails do not flash.

## [0.13.0-beta.1] - 2026-12-30

### Added

- **Upload folders open.** Every folder that is being uploaded can be opened to see the progress of each file, what waits, what is done and why a file failed.
- **Files of a share open directly.** Folders can be entered level by level, and pictures and videos open without saving the share first.
- **A copied share link opens a small window at once.** There is no need to switch to the app first, and the field for the password is in that window. The small window has a button in the taskbar.
- **Use as wallpaper.** Right-click a picture in the drive to make it the wallpaper of the app.
- **Choose which duplicates go.** Every copy has a checkbox, and any number may go or stay; the page tells you first when none would stay. An ordered list of rules decides which copy stays, and folders can be named to keep or to clear first.
- **Uploads and downloads have a number each.** Up to 10 uploads and up to 5 downloads at once, both 5 by default.
- The transfer page has "Start all".
- "Pack From Shared" and "My Pack" are pinned from the start and can be unpinned.

### Changed

- **Fewer notifications.** Uploads, downloads, cloud downloads, look-ups and subtitle searches send one notice when everything has ended, with the numbers that worked and failed. Nothing is sent while the window is in front.
- The same tag from different sites has one name. Existing tags are updated.
- All files, Recently added, Starred and the play history stay at the same place after a visit to another page.
- When an upload folder is paused, the next one starts at once, and continuing the first one no longer stops it.
- **No more waiting in front of a spinner.** Saving a share, adding links, uploading, packing, extracting, adding to a collection, changing a tag, making a folder and renaming close their window at once and go on in the background. A notice tells the result; when something failed, "View" brings the window back with everything you entered.
- The small window for a copied link closes as soon as you press "Save". A Windows notification or a notice in the main window tells the result.

### Fixed

- A saved share goes to the folder you chose, and "View folder" opens that folder.
- The page of a work refreshes when a subtitle is found or its folder changes, and "Open folder" opens the right folder.
- Works in several parts are listed and played in the right order.
- Performers without a photo are also looked up by name. Photos that an older version fetched are looked up once more.
- A look-up that was written no longer reports "Operation failed, please try again".
- A picture no longer flashes when the original has loaded.
- The window no longer freezes while it searches for duplicates, and the search can be stopped at any time.
- Searching a folder for duplicates is much faster. It no longer reads the index of the whole drive first.
- More than 100 files can be extracted at once.
- An archive that was just uploaded and does not open yet is tried again on its own, and then the page says that the server is still preparing it. Extracting shows a percentage and tells you when nothing has moved for a long time. After a failure, "Extract again" starts over.
- When files and folders are uploaded together, the notice counts the folders too.
- With a transparent look, "View folder" and "Undo" in the notice at the bottom stay blue instead of taking the colour of the text.
- The sidebar and the top bar no longer have a harsh white line at their edge over a dark wallpaper with a transparent look.
- The same goes for dialogs, menus, notices, the floating ball and glass buttons: their edges are soft and fade with the glass.
- Text buttons on cards, lists and dialogs stay blue with a transparent look.
- The first press on the floating ball, 设置, 上传 or 加入片单 opens its window at once instead of after a pause with a flash. The library no longer starts with an empty page the first time.
- "Retry failed" on the duplicates page leaves out the copies marked to stay.
- The cards of the duplicates page look the same before and after scrolling.
- Going back to a folder you have just seen shows its thumbnails at once. They no longer flash now and then.

### Live checks

Please try each item on a real account and report on each one. The stable 0.13.0 follows only when all are confirmed.

1. **A copied share link.** Copy a share link with a password in the browser: the small window opens at once and has a button in the taskbar. Press "Save": it closes at once, a notice tells the result later, and the files are in the folder you chose.
2. **Files of a share.** Without saving, enter a folder of a share and open a picture and a video.
3. **Upload folders.** Upload a folder with several files and open it to see the progress of each file. Pause it: the next one in line starts at once.
4. **No waiting windows.** Make a folder, rename, pack and add a link: the window closes at once and a notice tells the result. Let one fail on purpose (a name that is taken) and press "View": the window returns with what you entered.
5. **Duplicates.** Search a small folder: the result comes quickly. Move any number of copies to the trash; the page tells you first when none would stay. While the whole drive is searched, go to another page or press stop.
6. **Extracting many files.** Choose more than 100 files of an archive: all of them arrive in the target folder.
7. **A fresh archive.** Open an archive right after its upload: it opens, or the page says that the server is still preparing it. Extracting shows a percentage.
8. **Transparent look.** With your own wallpaper, set the transparency to 100: the edges of the sidebar, dialogs, notices and the ball are soft, text buttons on cards, lists and dialogs are blue, and all text is readable.
9. **Ball and settings.** After a restart, press the ball, the settings and "add to collection" for the first time: each window opens at once without a flash.
10. **Notifications.** Minimise the window and let several uploads or downloads end: one notification with the right numbers.
11. **Tags and works.** One tag has one name in the library, works in several parts play in order, and the page of a work refreshes when a subtitle is found.
12. **Wallpaper.** Right-click a picture in the drive and make it the wallpaper.
13. **Back to the same place.** Scroll down in All files, go to the transfer page and back: the list stands where it was, and the thumbnails do not flash.

## [0.12.0] - 2026-12-28

Everything that changed since the last stable version, 0.10.0. The sections of the betas below hold the details.

### Added

- **影库 (Library).** Import cloud folders and browse them by work, performer, series, studio, tag and list. Titles, performers, covers and Chinese subtitles can be looked up and are written to the drive after you confirm. Tags can be edited by hand.
- **Look-ups have a page in 传输.** 传输 now has four parts: PC downloads, uploads, cloud downloads and 刮削. There you follow the progress, choose a match or leave a title out, and write everything to the drive together. The floating ball shows the progress too.
- **整理文件夹… (Organize folders).** Puts a video and the photo set with the same number into one folder. It lists every change first, moves only what you tick, deletes nothing and can be undone.
- **Large uploads.** Drop hundreds of folders at once; each has one row with its progress. An upload goes on after a restart, is compared with the drive at the end, and sends missing files again.
- **Pictures of performers, and covers.** Covers are looked up at DMM, the maker's own site, JavLibrary and JavDB, in this order. The preview says when a cover has a watermark, and such a cover never replaces one you already have. Uncensored titles (东热, 一本道, 加勒比 and others) get their data and covers from their own sites.
- **More cloud download links.** ed2k, thunder and FTP links and torrent files. Copying a magnet link, or clicking one in the browser, opens a small window with a preview and a choice of the folder.
- **解包为文件夹 (Unpack to folder)** turns a `.tar` made by 打包为 tar back into a folder.
- **A full drive** is recognized in uploads, cloud downloads, saved shares, extraction, copies, restores and library writes. The message says what is done and what is not.
- The location picker can search folders. Uploading, creating and renaming warn about a name that is taken.
- Files without a preview can be downloaded directly.
- A diagnostics package can be exported with one click. Account data in it is redacted.

### Changed

- One click selects, a double-click or Enter opens, and every page has a right-click menu. In dialogs Enter confirms and Esc cancels.
- The status of shares and the rules for moving and copying match the official client. A share can be cancelled in any status.
- A search for a number ignores the hyphen.
- Controls, dialogs, menus and messages look the same on every page, and the color of the text follows the wallpaper.
- The player uses a newer libmpv (mpv 0.42.0).

### Fixed

- On accounts with very many files the first folder no longer stays blank for about ten seconds after the start, and creating a folder no longer waits for many seconds.
- Videos, pictures and documents no longer fail to open at random. After a lost connection the player gets a new link and continues at the same position; if that fails, it shows the reason and 重试.
- Without a network, a new folder, a rename or a refresh fails with a message at once and leaves no entry that does not exist.
- Archives that contain a folder open, and 打包为 tar works again.
- After an unfinished upload is removed, uploading the same file again keeps its name.
- With 「覆盖已有封面」 ticked the old cover goes to the trash and no longer stays beside the new one, and 影库 shows the new cover at once. Without the tick the cover you have is kept.
- After JavDB refuses, the app stops asking it and tries again after an hour.

### Removed

- The card for files that have no preview no longer has 用默认应用打开 (open with the default app): it never worked for files on the drive. Download the file first.

### Changes after beta.10

#### Added

- **影库 has a search.** The page 作品 finds numbers (with or without the hyphen), titles, performers, series and studios, and the numbers beside it follow.
- **JavLibrary is a new source of 刮削.** The first time, 刮削 shows 去验证: confirm once on the site itself. Until then the other sources are asked as usual, without a wait. Afterwards the app opens the site silently, without a window, and the titles that waited go on by themselves. The pass can be cleared in the settings.
- **Tags stand in groups.** The page of tags and the filter show themes, characters, costumes, body types, acts, play, categories and media; tags of your own are under 其他.
- **More makers' sites.** Titles of Caribbeancom PR, H4610, C0930, H0930 and FC2 take their data and cover from their own site.
- **Uploads can show folders or single files only**, and the summary counts both. 云下载 can select several records or all of them and remove them at once.
- **传输 has a page 刮削.** Look-ups of 影库 now stand beside downloads and uploads: follow the progress, filter by result, choose a match, leave a title out or retry it one by one, then write them to the drive together. You can keep choosing while titles are written, and stop at any time. The header of 影库 no longer shows the progress; one notice with 「查看」 leads to the page.
- While titles are looked up or written, the floating ball has a tab 刮削 with the progress and the newest titles.
- **云下载 moved into 传输**, beside PC downloads and uploads, so the sidebar has one entry less.

#### Changed

- **The rows of 传输 have the same buttons.** 打开文件夹 is one button everywhere, and the menu behind the three dots is now a delete button. With a selection only the bar at the bottom deletes; the header shows the count. Shift selects a range.
- **Performers carry the Japanese name of the source**, and only women are listed. When a title is looked up again, the preview names the performers that leave. English names written earlier are replaced by looking the title up once more.
- Pictures of performers come from DMM first and use at most two titles an hour of JavDB, so that its limit is left for 刮削.
- When JavDB limits the access, the message says from what time a retry makes sense. A title that lacks only its plot or series no longer asks JavDB, so that its limit is left for titles that need it.
- 刮削 on the page of a work, or with one work selected, shows and writes this work only. The results of other titles are in 传输 › 刮削.
- **The bar for selected items looks the same everywhere.** On every page it shows icons only, and the name appears as soon as the pointer is on one. 刮削 has its own icon instead of a magnifying glass.
- **The back button and the path no longer scroll away.** On the pages of performers, series, tags and works in 影库, in lists, in duplicate files and in a shared link, you can go back from anywhere on the page.
- **More titles get data and a cover.** 刮削 now asks in one order: DMM, the maker's own site (Knights Visual for KV), JavLibrary, then JavDB. What the first one leaves empty is filled by the next. A JavDB cover with a mark is taken when nothing else has one; it is labelled 「JavDB 封面 · 带水印」 in the preview and never replaces a cover that is already in the folder.
- When a title gets no cover, the preview says whether none was found or whether the picture could not be fetched this time.

#### Fixed

- **Performers, series and tags showed too many works.** Works that are no longer in 影库 were counted too. Now only the visible ones count.
- Fetching the pictures of performers goes on when you leave the page, and the app now says so. At the end it says how many were found, how many have no picture and how many are asked again later.
- The pages of a performer or a series no longer leave a large gap between the title and the path.
- **One work that needs a login shut JavDB for an hour.** JavDB shows uncensored and FC2 works to signed-in users only. The app took that for a refusal, and no later work was found. Now it skips only works of this kind and looks up the others as usual.
- **When several works share a number, nothing told which one to take.** Only titles were listed, and long ones lay on each other. The works now stand side by side with their cover, maker, date, length and performers, and the one closest in length to your video is marked.
- **With 「覆盖已有封面」 ticked the old cover stayed in the folder.** Only a cover named `fanart.jpg` was replaced, one named after the number was not. Now the old cover goes to the trash once the new one is in place; other stills stay. Without the tick the old cover stays and no second one is added. The poster in 影库 changes at once too; before, it took a restart of the app.
- **A write that was still running was shown as 写入未完成 · 写入中断** on the page of the work, although it then succeeded. Only a write that has really failed is listed there now.
- The ⋯ menu on the page of a work no longer touches the buttons above it.
- In the grid, the lower part of the letters g, j, p and y in file names is no longer cut off.
- **The app went on asking JavDB after it was refused.** One kind of refusal was not recognized, so every further title sent another request. The app now stops at the first one and asks again after an hour.
- More genres that DMM names in Japanese have a Simplified Chinese name in 影库 › 标签.
- **Older 东热 titles were never found.** Their site keeps them under an inner number that the app did not recognize. They now get their data and the large cover of the site. Performers have their Japanese names there, as on DMM and JavDB, and the tags have their Simplified Chinese names.
- A site that does not answer no longer makes the whole look-up of a title fail: when DMM fails, the next source is asked, and a title that DMM found stays found when JavDB refuses.
- **Without a network, moving along a playing video stopped it with no message.** It now reconnects once by itself at the place you chose; if that fails it shows the reason and 重试. A video that broke off is no longer kept as watched to the end.
- **A new folder or a rename without network left an entry that does not exist, and 重新核对 could not remove it.** A request that was never sent now fails at once and the list goes back; when the result is uncertain, the check shows what is really there.
- **A manual refresh without a network showed no message.** It now shows 「刷新失败，显示的是上次的内容」 and leaves the files already shown in place.
- Selecting files while a batch rename runs no longer puts one bottom bar over the other.
- Performer photos show faster in a library with many performers.

#### Removed

- The card of a file without a preview no longer has 「用默认应用打开」: it could never open a file of the drive. Download the file first.

## [0.12.0-beta.10] - 2026-12-26

This build only repairs what the check of beta.9 on a real account found. It has no new functions.

### Changed

- **透明度 works in 影库.** At 100 the library shows the wallpaper like the other pages. Titles and paths no longer stand in a box; their color follows the wallpaper so that they stay readable.
- **影库 has a back button** in front of the path on every page below its first level. Titles, covers and posters stand on one left edge.
- The header of 影库 stays in place while you scroll, and the works fade out below it.
- A folder whose videos carry several different numbers has no number in 影库 any more, so that scraping cannot write the data of one title into it. A number set by hand, an NFO file and scraped data stay as they are.
- Quitting and signing out count a folder upload as one transfer. A paused folder counts too while its last file is still being sent.
- **Tags have one language.** DMM names genres in Japanese and JavDB in Traditional Chinese, so the same tag could stand twice. Known genres now have one Simplified Chinese name, also in works you scraped before. Names that only describe the offer, such as ハイビジョン or 独占配信, are left out. NFO files in the drive are not rewritten.
- 其他文件 on the page of a work no longer lists `.nfo` files.
- The status texts in 我的分享 are in Chinese.
- The settings section 关于与更新 is now called 关于, because the app has no update check.

### Fixed

- **整理文件夹… left out folders right after an upload.** They are now known as soon as they are uploaded. The preview reads other unread folders by itself and offers 重试 when it cannot.
- **JavDB was reported as unavailable although it answered.** The app took an ordinary JavDB page for a check of the site and asked it nothing more for an hour. When JavDB does refuse, the row now says when to try again.
- **Older titles such as EKDV-321 were not found on DMM.** DMM keeps them under a number with a prefix of the maker. The app now asks for the known prefixes too.
- **A video that could not be opened showed only a black window.** The player now shows the reason and a button that closes it.
- **Several drops of folders are uploaded in the order you dropped them.** Folders of a later drop could push in between those of an earlier one.
- With a dark wallpaper and a high 透明度 the sidebar, the toolbar, messages and file rows switch to light text.
- In the wall of works the title stands clearly below its own cover, no longer halfway to the next row.
- On the page of a work the details, tags and buttons no longer stand close together.
- The scrape panel no longer lets the page shine through its text. The reason of a failure stands below the title and 重试 beside it.
- The card for unfinished writes stands under the title of a work, where nothing covers it, and stays readable in a narrow window.
- The transfer ball no longer lies over the last row of 影库 or over the play button of the last video, and its arrow is visible over dark covers.
- A folder that keeps only pictures after its video was moved no longer stays in 影库 as a work.
- **Large uploads:** the speed and the time left count only what is really being sent, not pauses and not files that were already in the drive. The check after each file needs fewer requests. A folder that waits again keeps its progress.
- The numbers beside the filters, the subtitles and the folders of 影库 are counted faster in a large drive.
- A finished search for titles says so and offers 放弃结果 when you do not want to write them. The panel of 撤销上次整理 says that it can be closed.
- Uploads show the final name of a file, not its temporary one.
- A long label name no longer pushes its number into a second line, and the bar for selected files no longer covers the last row of a list.
- The buttons of a row no longer lie over the toolbar while a list in 传输 scrolls.

### Live checks

This list replaces the one of beta.9. Checks 1–7 need your own hands. Please try them on your real account and report each one:

1. **Network cut while a video plays.** Turn the network off for half a minute: the player shows 网络传输中断 and 重试. With the network back, 重试 continues at the same position.
2. **Start right after Windows.** Restart the computer and open MyPikPak at once: the first folder appears without a wait of several seconds.
3. **Share status.** Compare a few entries of 我的分享 with the official client: each has the same status.
4. **Sign out and in again** with Google: the files, the settings and the library are still there.
5. **Drag and drop.** Drag a file and a folder from Explorer into the window: the upload dialog opens with both.
6. **Default application.** Double-click a file without a preview (`.bin`, `.pdf`) and choose 用默认应用打开: Windows opens it or asks for a program.
7. **External player.** Choose 外部播放器 in the player: the video opens there.
8. **Library writing.** Scrape a work and write the result. It finishes, and no `.mpk-….tmp` file appears in Files, search or downloads. Choose 重试 on a work that was stuck in an earlier beta: it finishes too.
9. **Actor pictures.** 影库 › 演员 › 获取头像: pictures appear while it runs, 停止 stops it, and an actor without a picture shows a letter.
10. **Covers.** Scrape a work without an official cover: the preview shows a cover and names its source.
11. **Codes.** Scrape `stars299`, `1pondo 010121_001`, `carib 010121-001`, `Tokyo-Hot n1500` and `HEYZO-1234`: each finds the right title.
12. **Subtitles.** Scrape `SSIS-001` or another known work with 同时下载字幕 ticked: a subtitle named after the video appears next to it.
13. **片单.** Right-click a nested list: 重命名, 移动到… and 删除 act on that list.
14. **Archives.** Open a zip that contains a folder, extract it, and choose 打开文件夹. Extract the same archive again: it starts at the folder of the archive, and 更改 chooses another one.
15. **Tar.** Select a folder and choose 打包为 tar: the row shows 打包中… until it is done. Then choose 解包为文件夹 on the `.tar`: the folder is back. A folder without files says why it cannot be packed.
16. **Copy and move.** A folder cannot be copied or moved into itself or its own subfolder, also not through the search of the picker.
17. **Upload.** Upload a file that already exists: 取消上传, 保留两者 and 跳过这些文件 each do what they say. Remove an unfinished upload and upload the file again: it keeps its name.
18. **Download.** Download the same file twice quickly: the second one is refused with a clear message.
19. **Cloud download.** Click a magnet link in the browser, with the app open and closed; copy a magnet link; open a torrent file. Each adds one task in the chosen folder. A copied web address (http or https) does not ask anything.
20. **Share links.** Paste a full link into 查看分享码. Create a share: the card keeps the file size.
21. **Right click.** Right-click the title area, an empty place and a row on several pages: the matching menu opens inside the window.
22. **Keyboard.** Ctrl+A, Delete, F2, F5 and Backspace on several pages; Enter and Esc in a few dialogs, also right after ticking a box, for example in 加入片单.
23. **Player.** Play an MP4 and an MKV with subtitles: seek, change the speed, and open an image while the video plays.
24. **Speed.** Change pages, open folders, search and scroll the library: no visible wait.
25. **Looks.** Go through the pages in a wide and a narrow window, with another wallpaper and brightness: nothing is cut or covered. Set 透明度 to 100: 影库 lets the wallpaper through like the other pages, and titles stand on it without a box and stay readable. With a dark wallpaper the text in the sidebar and in the file rows is light.
26. **Scraping without waiting.** Scrape several works: the first results appear while the rest is still being looked up. Write one of them, close the panel, open it again: the search went on.
27. **Organizing.** 影库 › ⋯ › 整理文件夹…: check the list for a few numbers you know, then organize one or two of them. The video and its photo set lie in one folder. 撤销上次整理 puts them back. Do it once right after uploading a folder: the new sets are in the list too.
28. **Large upload.** Drop several folders with many pictures: each has a row with its progress. Pause and continue one, close the app and open it again: the upload goes on, and in the end each folder holds every file once. The time left appears after about a minute of sending and stays plausible after a pause.
29. **Full drive.** When the drive is full, an upload or a cloud download says 云盘空间不足 and offers 查看空间. After making room, 继续 or 重试 works.
30. **JavDB.** Scrape several works one after the other: titles, performers and covers come from JavDB, and none of them says that it is unavailable.
31. **Way back and keyboard in 影库.** Open a work, a performer and a list, and go back with the button in front of the path, with Esc and with Backspace: you land at the same place. PageDown scrolls the wall right after you change the segment.
32. **Two drops.** Drop some folders, then some more while the first ones are being sent: the first ones are finished first.
33. **Older titles.** Scrape `EKDV-321` and one or two other old numbers: each finds the right title.
34. **Tags.** Open 影库 › 标签: the names are in Simplified Chinese, and no genre stands there twice. A tag you typed yourself is still there.

## [0.12.0-beta.9] - 2026-12-26

This build repairs what the check of beta.8 on a real account found. It also adds large uploads, the organizing of cloud folders in 影库 and faster scraping.

### Added

- **Large uploads.** Hundreds of folders with hundreds of files each can be dropped at once. 本地上传 shows one row per folder with its progress, a summary with the time left, and the files that failed. The upload goes on after a restart, compares every folder with the drive at its end and sends a missing file again. It keeps to a pace the server accepts and waits by itself when the server or the network asks for it.
- **整理文件夹… in 影库.** Videos and photo sets with the same number go into one folder. You see the whole list first and choose what to move; no file is deleted. 撤销上次整理 moves them back; a file that was moved again since then stays where it is and is listed.
- **云盘空间不足 is recognized everywhere**: in uploads, cloud downloads, saving a share, extracting, copying, restoring from the trash and writing in 影库. The message says what was done and what was not, and 查看空间 shows how much is left.
- **解包为文件夹.** A `.tar` made with 打包为 tar becomes a folder again, from the menu of the file and from its card.

### Changed

- **Scraping shows results at once.** Each work appears in the preview as soon as it is found, and it can be written while the others are still being looked up. The panel can be closed; the search goes on, and further works join it.
- **Copying a web address no longer asks for a cloud download.** Only magnet, ed2k, thunder and ftp links are noticed. An http or https address can still be pasted into 云下载 by hand.
- Extracting an archive a second time starts at the folder of the archive. 更改 chooses another one.
- The panel of the transfer ball lists finished cloud tasks too, and the newest one stands first. 完整传输 closes the panel.
- Enter confirms a dialog also when a check box has the focus, except in the batch rename dialog.
- The card for 永久删除 names the file when it is only one.
- The scrape preview says when a cover will be added, and names the site that refused.

### Fixed

- **Files without a preview** (`.pdf`, `.bin`, `.tar`) showed an error instead of the card with 下载 and 用默认应用打开.
- **Subtitles were never found at the first web source**, and its failure ended the search before the second one was asked.
- A folder without files says why it cannot be packed. When a pack of several folders stops in the middle, the notice names what is done, what failed and what was not started. The row shows 打包中… or 解包中… at once.
- A cloud task that fails is counted, shown and notified as failed. A removed task does not come back.
- 加入片单 no longer offers lists that were deleted, and shows the new name of a renamed one.
- The folder picker says why a result cannot be chosen, and confirms only a chosen result. A folder that holds only files no longer counts as empty.
- The path above the file list folds only when it does not fit.
- 进行中 in 云下载 looks for tasks on the next pages by itself when the first one has none.
- The performer page of the library opens faster when it holds many pictures.
- 上一项 and 下一项 in the player are off when there is nothing to go to.
- The panels of 片单 use the whole height of the page. A short notice and a result card no longer cover each other. Several gaps and alignments are corrected.

### Live checks

This list replaces the one of beta.8. Checks 1–7 need your own hands. Please try them on your real account and report each one:

1. **Network cut while a video plays.** Turn the network off for half a minute: the player shows 网络传输中断 and 重试. With the network back, 重试 continues at the same position.
2. **Start right after Windows.** Restart the computer and open MyPikPak at once: the first folder appears without a wait of several seconds.
3. **Share status.** Compare a few entries of 我的分享 with the official client: each has the same status.
4. **Sign out and in again** with Google: the files, the settings and the library are still there.
5. **Drag and drop.** Drag a file and a folder from Explorer into the window: the upload dialog opens with both.
6. **Default application.** Double-click a file without a preview (`.bin`, `.pdf`) and choose 用默认应用打开: Windows opens it or asks for a program.
7. **External player.** Choose 外部播放器 in the player: the video opens there.
8. **Library writing.** Scrape a work and write the result. It finishes, and no `.mpk-….tmp` file appears in Files, search or downloads. Choose 重试 on a work that was stuck in an earlier beta: it finishes too.
9. **Actor pictures.** 影库 › 演员 › 获取头像: pictures appear while it runs, 停止 stops it, and an actor without a picture shows a letter.
10. **Covers.** Scrape a work without an official cover: the preview shows a cover and names its source.
11. **Codes.** Scrape `stars299`, `1pondo 010121_001`, `carib 010121-001`, `Tokyo-Hot n1500` and `HEYZO-1234`: each finds the right title.
12. **Subtitles.** Scrape `SSIS-001` or another known work with 同时下载字幕 ticked: a subtitle named after the video appears next to it.
13. **片单.** Right-click a nested list: 重命名, 移动到… and 删除 act on that list.
14. **Archives.** Open a zip that contains a folder, extract it, and choose 打开文件夹. Extract the same archive again: it starts at the folder of the archive, and 更改 chooses another one.
15. **Tar.** Select a folder and choose 打包为 tar: the row shows 打包中… until it is done. Then choose 解包为文件夹 on the `.tar`: the folder is back. A folder without files says why it cannot be packed.
16. **Copy and move.** A folder cannot be copied or moved into itself or its own subfolder, also not through the search of the picker.
17. **Upload.** Upload a file that already exists: 取消上传, 保留两者 and 跳过这些文件 each do what they say. Remove an unfinished upload and upload the file again: it keeps its name.
18. **Download.** Download the same file twice quickly: the second one is refused with a clear message.
19. **Cloud download.** Click a magnet link in the browser, with the app open and closed; copy a magnet link; open a torrent file. Each adds one task in the chosen folder. A copied web address (http or https) does not ask anything.
20. **Share links.** Paste a full link into 查看分享码. Create a share: the card keeps the file size.
21. **Right click.** Right-click the title area, an empty place and a row on several pages: the matching menu opens inside the window.
22. **Keyboard.** Ctrl+A, Delete, F2, F5 and Backspace on several pages; Enter and Esc in a few dialogs, also right after ticking a box, for example in 加入片单.
23. **Player.** Play an MP4 and an MKV with subtitles: seek, change the speed, and open an image while the video plays.
24. **Speed.** Change pages, open folders, search and scroll the library: no visible wait.
25. **Looks.** Go through the pages in a wide and a narrow window, with another wallpaper and brightness: nothing is cut or covered.
26. **Scraping without waiting.** Scrape several works: the first results appear while the rest is still being looked up. Write one of them, close the panel, open it again: the search went on.
27. **Organizing.** 影库 › ⋯ › 整理文件夹…: check the list for a few numbers you know, then organize one or two of them. The video and its photo set lie in one folder. 撤销上次整理 puts them back.
28. **Large upload.** Drop several folders with many pictures: each has a row with its progress. Pause and continue one, close the app and open it again: the upload goes on, and in the end each folder holds every file once.
29. **Full drive.** When the drive is full, an upload or a cloud download says 云盘空间不足 and offers 查看空间. After making room, 继续 or 重试 works.

## [0.12.0-beta.8] - 2026-12-25

This build comes from a check of the whole app on a real account.

### Added

- **Actor pictures.** 影库 › 演员 has a button 获取头像. It looks for the missing pictures at JavDB, then at DMM, shows its progress and can be stopped. An actor without a picture shows the first character of the name.
- **Covers from JavDB** are the second choice when there is no official cover. A picture that carries the JavDB mark is not used. The preview names the source: JavDB 封面.
- **Torrent files.** 打开种子文件 now adds the task. Before, it always failed.
- **Keyboard.** Ctrl+A, Delete and F2 work anywhere on a page with a list, outside text fields. Enter confirms a dialog and Esc cancels it. F5 refreshes, Backspace goes back, Ctrl+Shift+N makes a folder and Ctrl+, opens the settings.
- **Right click anywhere.** Every page has a menu for the page itself, also in the title area, in the library and in 传输. With a menu open, a right click elsewhere opens the menu there.
- **Files without a preview**, such as `.pdf`, open a card with 下载 and 用默认应用打开. Before, nothing happened.

### Changed

- The trash shows how much time is left before a file is deleted. Before, it showed a date in the future as the time of deletion.
- 打包为 tar is offered for folders only, which is what the server supports.
- 手动填番号 accepts codes only and says so when the text is not one.
- The player uses a newer libmpv (mpv 0.42.0, build of 2026-12-24). The licence texts of libmpv and FFmpeg are now installed next to the app.
- In a narrow window the settings button sits in the side bar. Before, there was no way to the settings below 1120 px.

### Fixed

- **Library: writing back never finished.** Name, cover and subtitle were uploaded, but the last step always failed, and 重试 did too. 放弃 never leaves a folder without the old or the new version of a file.
- After a scrape, an open work shows its new people, tags and cover at once. Before, it had to be opened again.
- **片单: a right click on a nested list acted on its parent.** 删除, 移动到… and 重命名 were offered for the wrong list.
- **Archives that contain a folder** could not be opened. After an extraction the new folder now appears by itself and 打开文件夹 leads to it.
- 打包为 tar failed every time.
- A folder could be copied or moved into its own subfolder through the search of the folder picker.
- 刷新 did not look back ten minutes as intended, so some changes made elsewhere were missed.
- Opening an image could stop a video in another window.
- A removed, unfinished upload left a hidden file behind, and the next upload of the same file became `name(1)`.
- 查找重复 said there were none for a selected folder that it had not read.
- 查看分享码 accepts a full link. Saving your own share now says that the files are already yours.
- Works with a code no longer count as 无番号. A cover that could not be loaded because of the network is tried again by 重试.
- A failed read of the library says so and offers 重试. Before, the library looked empty.
- A removed cloud task leaves the panel at once, and a play record leaves the list at once and stays away.
- A double click on an entry at the bottom of the window could press a button of the selection bar that had just opened there. It now opens the entry.
- Menus stay inside the window. The selection bar, the notices and the transfer ball no longer cover each other.
- The loading, empty and failed states stand in the middle of every page, and a failed read always offers 重试.
- Many smaller corrections of spacing, cut texts, scroll bars, focus frames and wording.

### Live checks

This list replaces the one of beta.7. Checks 1–7 need your own hands. The others cover everything that changed since beta.5 and what earlier betas left open. Please try them on your real account and report each one:

1. **Network cut while a video plays.** Turn the network off for half a minute: the player shows 网络传输中断 and 重试. With the network back, 重试 continues at the same position.
2. **Start right after Windows.** Restart the computer and open MyPikPak at once: the first folder appears without a wait of several seconds.
3. **Share status.** Compare a few entries of 我的分享 with the official client: each has the same status.
4. **Sign out and in again** with Google: the files, the settings and the library are still there.
5. **Drag and drop.** Drag a file and a folder from Explorer into the window: the upload dialog opens with both.
6. **Default application.** Double-click a file without a preview (`.bin`, `.pdf`) and choose 用默认应用打开: Windows opens it or asks for a program.
7. **External player.** Choose 外部播放器 in the player: the video opens there.
8. **Library writing.** Scrape a work and write the result. It finishes, and no `.mpk-….tmp` file appears in Files, search or downloads. Choose 重试 on a work that was stuck in an earlier beta: it finishes too.
9. **Actor pictures.** 影库 › 演员 › 获取头像: pictures appear while it runs, 停止 stops it, and an actor without a picture shows a letter.
10. **Covers.** Scrape a work without an official cover: the preview shows a cover and names its source.
11. **Codes.** Scrape `stars299`, `1pondo 010121_001`, `carib 010121-001`, `Tokyo-Hot n1500` and `HEYZO-1234`: each finds the right title.
12. **Subtitles.** Scrape with 同时下载字幕 ticked: a subtitle named after the video appears next to it.
13. **片单.** Right-click a nested list: 重命名, 移动到… and 删除 act on that list.
14. **Archives.** Open a zip that contains a folder, extract it, and choose 打开文件夹.
15. **Tar.** Select a folder and choose 打包为 tar: the task finishes. For a file the entry is not offered.
16. **Copy and move.** A folder cannot be copied or moved into itself or its own subfolder, also not through the search of the picker.
17. **Upload.** Upload a file that already exists: 取消上传, 保留两者 and 跳过这些文件 each do what they say. Remove an unfinished upload and upload the file again: it keeps its name.
18. **Download.** Download the same file twice quickly: the second one is refused with a clear message.
19. **Cloud download.** Click a magnet link in the browser, with the app open and closed; copy a link; open a torrent file. Each adds one task in the chosen folder.
20. **Share links.** Paste a full link into 查看分享码. Create a share: the card keeps the file size.
21. **Right click.** Right-click the title area, an empty place and a row on several pages: the matching menu opens inside the window.
22. **Keyboard.** Ctrl+A, Delete, F2, F5 and Backspace on several pages; Enter and Esc in a few dialogs.
23. **Player.** Play an MP4 and an MKV with subtitles: seek, change the speed, and open an image while the video plays.
24. **Speed.** Change pages, open folders, search and scroll the library: no visible wait.
25. **Looks.** Go through the pages in a wide and a narrow window, with another wallpaper and brightness: nothing is cut or covered.

## [0.12.0-beta.7] - 2026-12-25

### Fixed

- **Keyboard focus with animations turned off.** When Windows animations are off, the selection bar could not take the keyboard focus for about 0.02 s after it opened. It now can as soon as it opens.

### Live checks

Beta.7 is beta.6 plus the fix above, so this list replaces the beta.6 list; none of its checks is confirmed yet. Checks 1–8 cover what changed since beta.5. The others are still open from earlier betas; the last six come from 0.11.0-beta.4. Please try them on your real account and report each one:

1. **New folder speed.** After deleting many files elsewhere (web page or phone), start the app, create a folder and move a file to the trash. Both show at once and finish within a few seconds.
2. **Same-name hint.** In 新建文件夹 and in 重命名, type a name that already exists in the folder: the card says so while you type. Click the suggested name and confirm: it works.
3. **Upload same name.** Upload a file that already exists in the target folder, once also in a folder with several hundred files: the dialog offers 取消上传 / 保留两者 / 跳过这些文件 and each choice does what it says.
4. **Magnet link in the browser.** First turn on 设置 › 基本 › 接管浏览器磁力链接 (turn it off and on again if another PikPak client took it over). With MyPikPak running, click a magnet link in the browser: the small popup opens with name, size and picture, the main window stays where it is, and 云下载 adds the task.
5. **Magnet link with the app closed.** Quit MyPikPak completely and click a magnet link: the app starts and shows the same card inside the main window.
6. **Copied link.** With MyPikPak minimized, copy a magnet or ed2k link: the popup has the same new layout. Turn off 设置 › 基本 › 保存前预览链接内容 and copy another one: the popup shows no picture and no size from the web.
7. **Cloud download folder.** In the popup choose another folder with 修改 and save. The next popup, the card in the app and the create form start with that folder.
8. **Player.** Open a video from a Library work page: while loading and after an error the player is dark (nothing shows through) and the buttons look normal. If the network breaks, you see 网络传输中断 with 重试; 重试 continues at the same position.
9. **Start-up speed.** Close the app completely, start it and open 文件 at once: the first folder appears without a wait of several seconds. Please try it twice, once right after starting Windows.
10. **Codes without a hyphen.** Scrape a work whose name has no hyphen, such as `stars299`: it is recognised and matched.
11. **Search without a hyphen.** Search for `stars299` and for `stars-299`: both show the same files.
12. **Move / copy rule.** Select a file and choose 复制到. The current folder shows 不能移动或复制到当前或当前子目录下 and cannot be confirmed; open another folder and 复制到此处 works. Try the same with 移动到 and with a selected folder's own subfolder.
13. **Folder picker search.** In 移动到 or the cloud-download location picker, type part of a folder name: matching folders appear instantly and can be chosen.
14. **Shares.** In 我的分享, statuses read like the official client (e.g. 文件已被删除); 取消分享 works on an active and on an invalid share; 复制链接 is missing for invalid shares; opening details or copying a link is instant for listed shares.
15. **Temp files.** After a Library scrape that writes to the cloud, no `.mpk-….tmp` file shows up in Files, search or downloads.
16. **Scrape speed.** Scrape a few works, including one that was slow before (e.g. ABF-017): each item finishes or says 未找到匹配 / 超时 within about 15 s.
17. **Tar.** Select files and choose 打包为 tar: the task starts and finishes.
18. **Downloads.** Download a file that already exists in the download folder: it is skipped with 本地已存在的文件将不会被重新下载. Download the same file twice quickly: the second says 文件下载中，请勿重复创建。
19. **Start-up search.** Right after start-up, search for a file name: results appear within a moment.
20. **Notices and selection bar.** Select files, choose 下载: the bar slides away and then the notice appears in the same place, without jumping. Repeat it once with Windows animations turned off (Windows 设置 › 辅助功能 › 视觉效果 › 动画效果): the bar still fades in and out.
21. **Still open from 0.12.0-beta.2.** Please also repeat beta.2 checks 1–5, 7 and 8 (background work stops cleanly, sign out and back in, retries after a network drop, dialogs and menus, loading and error states, diagnostics, keyboard focus).
22. **Looks and works the same.** Open Settings, a share dialog, the upload dialog, Transfers, the Library and the player: sizes, colours and spacing are the same as in beta.3. Then, in the Library, in a list (片单) and in the Trash, select items, use the right-click menu, and delete a list and undo it: everything behaves as before.
23. **No random open failures.** Open about 20 videos, images and documents in a row, also once after leaving MyPikPak idle for half an hour. None should fail to open.
24. **Subtitles.** In Library, scrape a work with 同时下载字幕 ticked. A subtitle named after the video appears next to it and the work shows 字幕.
25. **Uncensored works.** Scrape folders named like `1pondo 010121_001`, `carib 010121-001`, `Tokyo-Hot n1500`, `HEYZO-1234` and `FC2-PPV-1234567`. Each finds the right title; the first three show the official cover.
26. **Library navigation.** Open a work from the wall, then go back with the breadcrumb, Alt+← and the mouse back button. You return to the same scroll position. On an actor page, add a tag filter, then press Alt+←: you leave the actor page.
27. **Click model.** In Files, Library and 片单: one click selects, double click or Enter opens, right click selects and opens the menu, and clicking empty space clears the selection.
28. **Duplicate cleanup.** Run a cleanup. Any file the server cannot confirm is listed as skipped, and nothing unconfirmed goes to the trash.

## [0.12.0-beta.6] - 2026-12-24

### Added

- **Same-name hint while you type.** 新建文件夹 and 重命名 now say in the card when the folder already has an item with that name, and offer a free name you can apply with one click. The check uses the local search index.
- **A popup for magnet links clicked in the browser.** With the app running and signed in, the click opens a small window with the preview picture, name and size, one 云下载 button and the target folder; the main window stays where it is. The card inside the app has the same layout and keeps 高级添加.
- **The cloud download folder is remembered** for each account and shared by the popup, the card and the create form. A folder that no longer exists falls back to the root folder.

### Fixed

- **New folder and other actions could take many seconds.** When many files had been deleted elsewhere, saving that to the search index read the whole index once per deleted item and held up everything that was waiting to save. It now reads only the deleted folders. Folder statistics had the same problem.
- **Playback that lost its connection kept using the broken link.** Reconnecting, automatic or with 重试, now asks for a new link first and continues at the same position. Opening the video again no longer reuses the broken link either.
- The log now records why a download or playback connection broke. It contains no links or file names.
- Creating or renaming to a name that is already taken showed a general error on the page. The card now stays open with your text and the reason.
- Packing to tar and moving a collection now show a failure in the card and keep what you entered.
- The folder picker in the popup fills the window and no longer shows a search box that could not search.
- The same-name check before an upload now covers the whole target folder, not only the first page of its list.

### Live checks

Checks 1–8 cover what changed in this build. The others are still open from earlier betas; the last six come from 0.11.0-beta.4 and were missing in later lists. Please try them on your real account and report each one:

1. **New folder speed.** After deleting many files elsewhere (web page or phone), start the app, create a folder and move a file to the trash. Both show at once and finish within a few seconds.
2. **Same-name hint.** In 新建文件夹 and in 重命名, type a name that already exists in the folder: the card says so while you type. Click the suggested name and confirm: it works.
3. **Upload same name.** Upload a file that already exists in the target folder, once also in a folder with several hundred files: the dialog offers 取消上传 / 保留两者 / 跳过这些文件 and each choice does what it says.
4. **Magnet link in the browser.** First turn on 设置 › 基本 › 接管浏览器磁力链接 (turn it off and on again if another PikPak client took it over). With MyPikPak running, click a magnet link in the browser: the small popup opens with name, size and picture, the main window stays where it is, and 云下载 adds the task.
5. **Magnet link with the app closed.** Quit MyPikPak completely and click a magnet link: the app starts and shows the same card inside the main window.
6. **Copied link.** With MyPikPak minimized, copy a magnet or ed2k link: the popup has the same new layout. Turn off 设置 › 基本 › 保存前预览链接内容 and copy another one: the popup shows no picture and no size from the web.
7. **Cloud download folder.** In the popup choose another folder with 修改 and save. The next popup, the card in the app and the create form start with that folder.
8. **Player.** Open a video from a Library work page: while loading and after an error the player is dark (nothing shows through) and the buttons look normal. If the network breaks, you see 网络传输中断 with 重试; 重试 continues at the same position.
9. **Start-up speed.** Close the app completely, start it and open 文件 at once: the first folder appears without a wait of several seconds. Please try it twice, once right after starting Windows.
10. **Codes without a hyphen.** Scrape a work whose name has no hyphen, such as `stars299`: it is recognised and matched.
11. **Search without a hyphen.** Search for `stars299` and for `stars-299`: both show the same files.
12. **Move / copy rule.** Select a file and choose 复制到. The current folder shows 不能移动或复制到当前或当前子目录下 and cannot be confirmed; open another folder and 复制到此处 works. Try the same with 移动到 and with a selected folder's own subfolder.
13. **Folder picker search.** In 移动到 or the cloud-download location picker, type part of a folder name: matching folders appear instantly and can be chosen.
14. **Shares.** In 我的分享, statuses read like the official client (e.g. 文件已被删除); 取消分享 works on an active and on an invalid share; 复制链接 is missing for invalid shares; opening details or copying a link is instant for listed shares.
15. **Temp files.** After a Library scrape that writes to the cloud, no `.mpk-….tmp` file shows up in Files, search or downloads.
16. **Scrape speed.** Scrape a few works, including one that was slow before (e.g. ABF-017): each item finishes or says 未找到匹配 / 超时 within about 15 s.
17. **Tar.** Select files and choose 打包为 tar: the task starts and finishes.
18. **Downloads.** Download a file that already exists in the download folder: it is skipped with 本地已存在的文件将不会被重新下载. Download the same file twice quickly: the second says 文件下载中，请勿重复创建。
19. **Start-up search.** Right after start-up, search for a file name: results appear within a moment.
20. **Notices and selection bar.** Select files, choose 下载: the bar slides away and then the notice appears in the same place, without jumping.
21. **Still open from 0.12.0-beta.2.** Please also repeat beta.2 checks 1–5, 7 and 8 (background work stops cleanly, sign out and back in, retries after a network drop, dialogs and menus, loading and error states, diagnostics, keyboard focus).
22. **Looks and works the same.** Open Settings, a share dialog, the upload dialog, Transfers, the Library and the player: sizes, colours and spacing are the same as in beta.3. Then, in the Library, in a list (片单) and in the Trash, select items, use the right-click menu, and delete a list and undo it: everything behaves as before.
23. **No random open failures.** Open about 20 videos, images and documents in a row, also once after leaving MyPikPak idle for half an hour. None should fail to open.
24. **Subtitles.** In Library, scrape a work with 同时下载字幕 ticked. A subtitle named after the video appears next to it and the work shows 字幕.
25. **Uncensored works.** Scrape folders named like `1pondo 010121_001`, `carib 010121-001`, `Tokyo-Hot n1500`, `HEYZO-1234` and `FC2-PPV-1234567`. Each finds the right title; the first three show the official cover.
26. **Library navigation.** Open a work from the wall, then go back with the breadcrumb, Alt+← and the mouse back button. You return to the same scroll position. On an actor page, add a tag filter, then press Alt+←: you leave the actor page.
27. **Click model.** In Files, Library and 片单: one click selects, double click or Enter opens, right click selects and opens the menu, and clicking empty space clears the selection.
28. **Duplicate cleanup.** Run a cleanup. Any file the server cannot confirm is listed as skipped, and nothing unconfirmed goes to the trash.

## [0.12.0-beta.5] - 2026-12-22

### Added

- **Slow starts explain themselves.** The log now records when each start-up stage finished and which database job was held for a long time. It contains no file names or account data.

### Changed

- **Search ignores the hyphen in work codes.** `stars299`, `stars-299` and `stars_299` find the same files. Other keywords search exactly as before.
- The code of the Library, lists, Trash and folder pickers was reorganised. They should look and work exactly as before.

### Fixed

- **Slow first folder after a start.** On an account with about a million files, the first folder could stay empty for about ten seconds, because a background count kept the database connection the list was waiting for. The list now uses whichever connection is free first, and the count itself is much faster.
- Start-up clean-up and the cache size estimate no longer read the whole search index.
- Library scraping, subtitle jobs and other background work no longer hold up folder lists while they save to the database.
- **Work codes without a hyphen**, such as `stars299`, are recognised in the Library and when scraping.
- Thumbnails that fail for a normal reason are no longer logged as warnings, and leaving a folder early is no longer counted as a timeout.

### Live checks

Checks 1–3 are new in this build. The others are still open from earlier betas. Please try them on your real account and report each one:

1. **Start-up speed.** Close the app completely, start it and open 文件 at once: the first folder appears without a wait of several seconds. Please try it twice, once right after starting Windows.
2. **Codes without a hyphen.** Scrape a work whose name has no hyphen, such as `stars299`: it is recognised and matched.
3. **Search without a hyphen.** Search for `stars299` and for `stars-299`: both show the same files.
4. **New folder.** In a subfolder of Files, create a folder. It appears at once in the list without refreshing.
5. **Move / copy rule.** Select a file and choose 复制到. The current folder shows 不能移动或复制到当前或当前子目录下 and cannot be confirmed; open another folder and 复制到此处 works. Try the same with 移动到 and with a selected folder's own subfolder.
6. **Folder picker search.** In 移动到 or the cloud-download location picker, type part of a folder name: matching folders appear instantly and can be chosen.
7. **Upload same name.** Upload a file that already exists in the target folder: the dialog offers 取消上传 / 保留两者 / 跳过这些文件 and each choice does what it says.
8. **Shares.** In 我的分享, statuses read like the official client (e.g. 文件已被删除); 取消分享 works on an active and on an invalid share; 复制链接 is missing for invalid shares; opening details or copying a link is instant for listed shares.
9. **Temp files.** After a Library scrape that writes to the cloud, no `.mpk-….tmp` file shows up in Files, search or downloads.
10. **Scrape speed.** Scrape a few works, including one that was slow before (e.g. ABF-017): each item finishes or says 未找到匹配 / 超时 within about 15 s.
11. **Player.** Open a video from a Library work page: while loading and after an error the player is dark (nothing shows through); buttons look normal; if the network blips, you see 网络传输中断 with 重试, and 重试 continues playback.
12. **Tar.** Select files and choose 打包为 tar: the task starts and finishes.
13. **Downloads.** Download a file that already exists in the download folder: it is skipped with 本地已存在的文件将不会被重新下载. Download the same file twice quickly: the second says 文件下载中，请勿重复创建。
14. **Start-up search.** Right after start-up, search for a file name: results appear within a moment.
15. **Notices and selection bar.** Select files, choose 下载: the bar slides away and then the notice appears in the same place, without jumping.
16. **Still open from 0.12.0-beta.2.** Please also repeat beta.2 checks 1–5, 7 and 8 (background work stops cleanly, sign out and back in, retries after a network drop, dialogs and menus, loading and error states, diagnostics, keyboard focus); check 6 is replaced by check 4 above.
17. **Looks and works the same.** Open Settings, a share dialog, the upload dialog, Transfers, the Library and the player: sizes, colours and spacing are the same as in beta.3. Then, in the Library, in a list (片单) and in the Trash, select items, use the right-click menu, and delete a list and undo it: everything behaves as before.

## [0.12.0-beta.4] - 2026-12-20

### Changed

- **No new features and no intended visual change.** The look of every shared control now lives with the control itself, so a page can no longer change its size or colours by accident.

### Removed

- Three interface components that no page used any more.

### Live checks

These are the checks of 0.12.0-beta.3, still open, plus one for this build. Please try them on your real account and report each one:

1. **New folder.** In a subfolder of Files, create a folder. It appears at once in the list without refreshing.
2. **Move / copy rule.** Select a file and choose 复制到. The current folder shows 不能移动或复制到当前或当前子目录下 and cannot be confirmed; open another folder and 复制到此处 works. Try the same with 移动到 and with a selected folder's own subfolder.
3. **Folder picker search.** In 移动到 or the cloud-download location picker, type part of a folder name: matching folders appear instantly and can be chosen.
4. **Upload same name.** Upload a file that already exists in the target folder: the dialog offers 取消上传 / 保留两者 / 跳过这些文件 and each choice does what it says.
5. **Shares.** In 我的分享, statuses read like the official client (e.g. 文件已被删除); 取消分享 works on an active and on an invalid share; 复制链接 is missing for invalid shares; opening details or copying a link is instant for listed shares.
6. **Temp files.** After a Library scrape that writes to the cloud, no `.mpk-….tmp` file shows up in Files, search or downloads.
7. **Scrape speed.** Scrape a few works, including one that was slow before (e.g. ABF-017): each item finishes or says 未找到匹配 / 超时 within about 15 s.
8. **Player.** Open a video from a Library work page: while loading and after an error the player is dark (nothing shows through); buttons look normal; if the network blips, you see 网络传输中断 with 重试, and 重试 continues playback.
9. **Tar.** Select files and choose 打包为 tar: the task starts and finishes.
10. **Downloads.** Download a file that already exists in the download folder: it is skipped with 本地已存在的文件将不会被重新下载. Download the same file twice quickly: the second says 文件下载中，请勿重复创建。
11. **Start-up search.** Right after start-up, search for a file name: results appear within a moment.
12. **Notices and selection bar.** Select files, choose 下载: the bar slides away and then the notice appears in the same place, without jumping.
13. **Still open from 0.12.0-beta.2.** Please also repeat beta.2 checks 1–5, 7 and 8 (background work stops cleanly, sign out and back in, retries after a network drop, dialogs and menus, loading and error states, diagnostics, keyboard focus); check 6 is replaced by check 1 above.
14. **Looks the same.** Open Settings, a share dialog, the upload dialog, Transfers, the Library and the player: sizes, colours and spacing are the same as in beta.3.

## [0.12.0-beta.3] - 2026-12-19

### Added

- **Folder picker search.** The move/copy/download location picker is larger and can search your folders (local index, instant).
- **Upload same-name dialog.** Uploading files whose names already exist in the target folder asks 取消上传 / 保留两者 / 跳过这些文件, like the official client.
- **取消分享 on every share.** Every row in My Shares, in any status, can be cancelled; the row ⋯ button opens the menu.
- **修改时间 column** in My Shares.
- Library scraping shows the current step for each item (正在查询元数据 → 正在匹配封面 → 未找到匹配 / 超时).

### Changed

- **Share status matches the official client.** All official statuses are shown (e.g. 文件已被删除 instead of 已取消分享, 该分享已被禁止访问, 审核中); active shares show 永久有效 / N天后过期 / N小时后过期. 复制链接 is offered only for shares that still work.
- **Move and copy follow the official rule.** Neither can target the current folder or a subfolder of a selected folder; the picker says 不能移动或复制到当前或当前子目录下. 复制到此处 means the folder you are viewing.
- **One look for notices.** Short confirmations and persistent errors share one card style; errors stay until closed and offer 重试 / 关闭.
- **Selection bar and notices no longer jump.** After 下载 / 移动 / 移到回收站 the bar slides away first, then the notice appears in the same place; if nothing was added, the notice is withdrawn and your selection comes back.
- **Faster scraping.** DMM cover probing stops early on region redirects, tries at most 4 fallbacks, and every item finishes within 15 s instead of hanging in 正在查找.
- **Opening a folder from the Library is instant** (local index first).
- **Faster local search at start-up** on large drives (seconds → milliseconds).
- Library tabs keep their scroll position; the Library header and scrape panel overlay use the shared sticky header and scrim.
- Duplicates: header controls share one height and never clip; on narrow windows 最小大小 / 保留策略 move into a filter menu; 打开所在文件夹 is an icon at the end of each row; the cleanup bar matches the selection bar.
- Search box, password fields and other form fields share one control style and a single focus ring.
- Local downloads skip files that already exist (本地已存在的文件将不会被重新下载); adding a file that is already downloading says 文件下载中，请勿重复创建。
- Cloud links: longer magnet links, thunder:// links ending in /, ed2k names containing %7C, international domain names and IPv6 hosts are accepted; 读取剪贴板 also reads ed2k / thunder / ftp links.

### Fixed

- **New folders appear immediately** where you created them, without refreshing.
- **打包为 tar works again** (it failed before reaching the app).
- **Player:** no longer see-through over the Library while loading or after an error; buttons are no longer white boxes; a dropped video chunk is retried and shows 网络传输中断 with 重试 instead of 播放链接已失效; switching videos quickly no longer shows a stale error.
- Scrape temporary files (`.mpk-….tmp`) never show up in lists, search or downloads, and leftovers are cleaned up.
- Right-click on empty space anywhere in the Files list (below the filters and at the right edge) opens the menu.
- My Shares columns line up with their headers; long status text no longer overflows.
- Share create/update that timed out is reconciled correctly instead of being reported as failed.
- Every change that modifies data is now logged, so failures can be traced.

### Live checks

Please try these on your real account and report each one:

1. **New folder.** In a subfolder of Files, create a folder. It appears at once in the list without refreshing.
2. **Move / copy rule.** Select a file and choose 复制到. The current folder shows 不能移动或复制到当前或当前子目录下 and cannot be confirmed; open another folder and 复制到此处 works. Try the same with 移动到 and with a selected folder's own subfolder.
3. **Folder picker search.** In 移动到 or the cloud-download location picker, type part of a folder name: matching folders appear instantly and can be chosen.
4. **Upload same name.** Upload a file that already exists in the target folder: the dialog offers 取消上传 / 保留两者 / 跳过这些文件 and each choice does what it says.
5. **Shares.** In 我的分享, statuses read like the official client (e.g. 文件已被删除); 取消分享 works on an active and on an invalid share; 复制链接 is missing for invalid shares; opening details or copying a link is instant for listed shares.
6. **Temp files.** After a Library scrape that writes to the cloud, no `.mpk-….tmp` file shows up in Files, search or downloads.
7. **Scrape speed.** Scrape a few works, including one that was slow before (e.g. ABF-017): each item finishes or says 未找到匹配 / 超时 within about 15 s.
8. **Player.** Open a video from a Library work page: while loading and after an error the player is dark (nothing shows through); buttons look normal; if the network blips, you see 网络传输中断 with 重试, and 重试 continues playback.
9. **Tar.** Select files and choose 打包为 tar: the task starts and finishes.
10. **Downloads.** Download a file that already exists in the download folder: it is skipped with 本地已存在的文件将不会被重新下载. Download the same file twice quickly: the second says 文件下载中，请勿重复创建。
11. **Start-up search.** Right after start-up, search for a file name: results appear within a moment.
12. **Notices and selection bar.** Select files, choose 下载: the bar slides away and then the notice appears in the same place, without jumping.
13. **Still open from 0.12.0-beta.2.** Please also repeat beta.2 checks 1–5, 7 and 8 (background work stops cleanly, sign out and back in, retries after a network drop, dialogs and menus, loading and error states, diagnostics, keyboard focus); check 6 is replaced by check 1 above.

## [0.12.0-beta.2] - 2026-12-18

### Changed

- The Windows release now uses the installer verified by CI. The release job checks its source commit and SHA-256 before publishing.

### Fixed

- Switching a category filter or sort order while a list is still loading pages now refreshes the list and loads later pages reliably.
- Opening a collection item menu with the keyboard just after switching collections keeps focus in the menu.
- Developer tools now recognize Windows short paths in the Agent hook. Browser and Rust tests wait for asynchronous work to finish more reliably.

### Live checks

Please try these on your real account and report each one:

1. **Background work stops cleanly.** Start a Library scrape with 同时下载字幕 ticked and a cloud download, then quit MyPikPak from the tray. It closes within a few seconds and no MyPikPak process is left in Task Manager. After reopening, Files, Library and Transfers work normally and no task appears twice.
2. **Sign out and back in.** While a sync or scrape is running, sign out, then sign in again. No error appears, and the file list and Library load normally.
3. **Retries after a network drop.** Turn Wi-Fi off for about 30 seconds while browsing Files and opening a video, then turn it back on. MyPikPak shows an error with 重试 (not a frozen page), and 重试 works once the network is back.
4. **Dialogs and menus.** Delete a file (confirmation dialog), open the right-click menu near the bottom-right edge of the window, and open the sort menu. Each opens in place without being cut off; Esc closes it and focus returns where it was.
5. **Loading and error states.** Open Files, Library, 片单 and Transfers right after start-up. Each shows its content or a loading placeholder at once, never a blank page.
6. **New folder.** In a subfolder of Files, create a new folder. You stay in that subfolder and the new folder appears there.
7. **Diagnostics.** 设置 › 关于与更新 › 导出诊断包 still creates a folder on the desktop; the logs contain no email address, token or Windows user path.
8. **Keyboard focus.** Switch collections, select a row and immediately press Shift+F10. Use the arrow keys in the menu, then press Esc. Focus should return to the row.

## [0.12.0-beta.1] - 2026-12-18

Pre-release: a large internal rework of background work, retries, logging, dialogs, menus and loading/error states. Behaviour should be unchanged, but it needs live checks on a real account (see Live checks in the release notes). Includes everything in 0.11.0-beta.1 to beta.4.

### Changed

- **Background work has one owner.** Sync, search indexing, playback, subtitle and thumbnail jobs and transfers now start and stop through one task registry, so closing the app stops them cleanly instead of leaving work running.
- **One retry rule for network calls.** Every PikPak and scraper request that can be retried uses the same policy (back-off, limits and the reason it gives up), and errors are classified in one place.
- **Logs are redacted in one place.** Every log line passes through the same redactor (tokens, emails, account ids, user-profile paths), not only the diagnostics export.
- **Dialogs, menus and states look and behave the same everywhere.** Confirmation dialogs, pop-up menus, loading placeholders, error messages with 重试, and pending buttons now come from one shared implementation each; reduced-motion settings apply to every animation.
- Database reads and user writes go through one access path, keeping user actions ahead of background batches.

### Fixed

- Creating a folder in Files keeps you in the current folder.
- Long transfer task details are cut off with an ellipsis instead of overflowing; hovering shows the full text.
- Lists keep their bottom spacing so the last rows are never hidden behind the floating button.

### Live checks

Please try these on your real account and report each one:

1. **Background work stops cleanly.** Start a Library scrape with 同时下载字幕 ticked and a cloud download, then quit MyPikPak from the tray. It closes within a few seconds and no MyPikPak process is left in Task Manager. After reopening, Files, Library and Transfers work normally and no task appears twice.
2. **Sign out and back in.** While a sync or scrape is running, sign out, then sign in again. No error appears, and the file list and Library load normally.
3. **Retries after a network drop.** Turn Wi-Fi off for about 30 seconds while browsing Files and opening a video, then turn it back on. MyPikPak shows an error with 重试 (not a frozen page), and 重试 works once the network is back.
4. **Dialogs and menus.** Delete a file (confirmation dialog), open the right-click menu near the bottom-right edge of the window, and open the sort menu. Each opens in place without being cut off; Esc closes it and focus returns where it was.
5. **Loading and error states.** Open Files, Library, 片单 and Transfers right after start-up. Each shows its content or a loading placeholder at once, never a blank page.
6. **New folder.** In a subfolder of Files, create a new folder. You stay in that subfolder and the new folder appears there.
7. **Diagnostics.** 设置 › 关于与更新 › 导出诊断包 still creates a folder on the desktop; the logs contain no email address, token or Windows user path.

## [0.11.0-beta.4] - 2026-12-16

Pre-release: subtitle download, uncensored scraping, the clipboard link preview and the random open failures fix need live checks on a real account (see Live checks in the release notes). Includes everything in 0.11.0-beta.1 to beta.3.

### Added

- **Subtitles while scraping.** The scrape panel has 同时下载字幕: after a work is written back, MyPikPak looks for a Chinese subtitle (the PikPak server first, then Xunlei, then SubtitleCat) and saves it next to the main video with the video's name. Only an exact code match is accepted (a longer code or a code glued to other letters is rejected), and a folder that already has a subtitle is left alone. Works show 字幕 once it lands; a failed search shows the reason with 重试.
- **Uncensored works can be scraped.** Folder names from 1pondo, 10musume, Pacopacomama, Caribbeancom, Tokyo-Hot, HEYZO and FC2 are recognised; the first five are scraped from the official sites (official cover only), HEYZO and FC2 through JavDB. A code you type by hand also decides which site is asked.
- **Link preview in the clipboard popup.** Copying a magnet or ed2k link shows the name, size and cover before you add it (whatslink.info, on by default; 设置 › 基本 › 保存前预览链接内容 turns it off). The popup opens centred, as in the official client.
- **一键导出诊断包.** 设置 › 关于与更新 › 导出诊断包 copies the logs and a version file into a folder on the desktop. Logs are redacted again on export (tokens, emails, account ids, user-profile paths). Beta versions turn detailed logging on by default; switching it off sticks.

### Changed

- **Library navigation keeps your place.** Going back (breadcrumb, Alt+←, mouse back button) returns to the same scroll position and selection; breadcrumbs show the real path; the work page puts a natural-ratio cover first, lists plain facts with a copy button for the code, and shows the last watched position.
- **One click model everywhere:** single click selects and shows the actions, double click or Enter opens, right click selects and opens the menu, clicking empty space clears the selection.
- **Controls have one size everywhere.** Filter chips, segmented controls, sort and select menus, and icon buttons now use the same heights, fonts and radii on every page.
- **Duplicate cleanup never deletes a file it could not verify.** Files the server could not confirm are skipped and listed (无法确认已跳过 vs 已跳过); a cleanup that fails half way keeps what was already moved to the trash, with 撤销 and 重试 working on the right files.
- Library write-back failures now say why, and diagnostics record the server's error code.

### Fixed

- **Videos, images and documents no longer fail to open at random.** When the server asked for a fresh captcha with a plain-text description, MyPikPak did not recognise it and gave up; it now refreshes the captcha and retries once.
- Scrolling the Library wall no longer jumps rows; clicking a cover opens it in the viewer.

### Live checks

Please try these on your real account and report each one:

1. **No random open failures.** Open about 20 videos, images and documents in a row, also once after leaving MyPikPak idle for half an hour. None should fail to open.
2. **Clipboard popup.** With MyPikPak minimized, copy a magnet or ed2k link. A centred popup shows the name, size and cover; 立即添加 adds it. Turn off 设置 › 基本 › 保存前预览链接内容 and copy again: the popup shows the plain card.
3. **Subtitles.** In Library, scrape a work with 同时下载字幕 ticked. A subtitle named after the video appears next to it and the work shows 字幕.
4. **Uncensored works.** Scrape folders named like `1pondo 010121_001`, `carib 010121-001`, `Tokyo-Hot n1500`, `HEYZO-1234` and `FC2-PPV-1234567`. Each finds the right title; the first three show the official cover.
5. **Library navigation.** Open a work from the wall, then go back with the breadcrumb, Alt+← and the mouse back button. You return to the same scroll position. On an actor page, add a tag filter, then press Alt+←: you leave the actor page.
6. **Click model.** In Files, Library and 片单: one click selects, double click or Enter opens, right click selects and opens the menu, and clicking empty space clears the selection.
7. **Duplicate cleanup.** Run a cleanup. Any file the server cannot confirm is listed as skipped, and nothing unconfirmed goes to the trash.
8. **Diagnostics.** 设置 › 关于与更新 › 导出诊断包 creates a folder on the desktop with the logs and about.txt. It contains no email address or Windows user path.

## [0.11.0-beta.3] - 2026-12-15

Pre-release: adding an ed2k link to cloud download still needs a live check on a real account; everything else is verified. Includes everything in 0.11.0-beta.1 and 0.11.0-beta.2.

### Added

- **More cloud download link types, as in the official client.** The new cloud download dialog accepts ed2k (`ed2k://|file|…`), Thunder (`thunder://`, decoded to the real address before submitting) and FTP links besides magnet and HTTP(S) links and `.torrent` files, and lists the supported types under the input. ed2k links show the decoded file name and size.
- **Clipboard links pop up even while MyPikPak is minimized.** Copying a magnet, ed2k, `thunder://` or FTP link is noticed the moment it is copied (system clipboard listener, no polling). With MyPikPak in front, the prompt opens inside the window; otherwise a small always-on-top popup appears at the bottom right without restoring the main window. Every link type has 立即添加; after a successful add the popup shows the cover and closes by itself after a few seconds, and on failure it stays open with the reason and 重试. Up to five popups stack; more than five links open one summary popup. The same links are offered once per 12 hours, as in the official client. HTTP(S) links are still not detected.
- **Subtitle detection in Library.** Works whose folder holds `.srt`, `.ass`, `.ssa` or `.vtt` files show a 字幕 badge; the work page lists the subtitle files, and a 有字幕 filter sits next to 全部 / 未刮削 / 失败.
- **Scrape progress at a glance.** A header entry shows 获取中 i/k while metadata is fetched, 刮削中 n/m while writing back, or 写入未完成 N when only failures remain; it opens a list of every work with 重试 / 放弃 (also for all at once). Clicking 写入云盘 closes the scrape panel immediately and the work continues in the background.

### Changed

- **Library imports from Files and from Library behave the same.** 导入到影库 in the Files menu and 导入… in Library share one path; 正在识别作品… stays visible until that import's own sync finishes, even if Library is not open, and then reports how many works were found.
- **Library pages load in pages.** The work wall and the Actors, Series, Studios and Tags segments load more as you scroll; searching an entity segment and the filter menus queries the whole library instead of the loaded rows.
- **Library headers use the shared controls** (segmented control, sort menu, back button, header buttons), matching the rest of the app.
- **Library layout cleanup.** The filter row sits right under the header and stays visible while scrolling; the header count follows the segment (works, actors, tags…); 继续观看 is hidden when it would only repeat 最近加入; 导入影库文件夹… lives in the toolbar like 新建文件夹, and 刮削全部未刮削 collapses to an icon in narrow windows; menus stay inside the window and scroll; the scrape panel opens below the header with a close button; long names in 片单 are truncated (the work page keeps the full title).
- **Faster Library on large drives.** Later pages no longer recount the whole library, syncs after small changes load only the affected works, filter menus fetch only the open list, entity pages read a maintained work count, and batch tag editing loads all selected works in one request.

### Fixed

- Library syncs no longer run twice in parallel: every sync is queued on one background worker, and the page refreshes when it finishes.
- Merging duplicate library roots counts affected works with one request instead of one per root.
- The hidden login window no longer runs workspace features after a session restore, which logged about ten denied commands on every start.
- 「打开所在文件夹」 from a 片单 work no longer turns the window blank: a thumbnail update loop was fixed, and a page that fails now shows an in-page error with 重试 instead of a blank app.
- The Library work page's 打开所在文件夹, 下载 and 加入合集 buttons now work (they did nothing before).
- Existing `movie.nfo` files are imported after each Library sync again (the import crashed in the background).
- 发现 N 部作品 is shown once per change instead of on every page visit.

## [0.11.0-beta.2] - 2026-12-14

### Fixed

- **Library import now finds works, and the client no longer slows down after opening Library.** Work discovery walked the local index with a query plan that scanned the whole index once per folder, so on large drives (about one million indexed entries) the sync never finished: imported folders showed no works, one CPU core stayed busy, and the database write-ahead log grew without bound, slowing every page. Discovery now walks folders through the parent index (about 3 s for 3,300 folders on a 1 M-entry index), and a query-plan test guards the access path.

## [0.11.0-beta.1] - 2026-12-14

### Added

- **Library (影库) with local-index work discovery.** Pick cloud folders as library roots from the Library header, empty state, or the Files folder menu. Works are discovered immediately from SQLite without scanning the network, and keep their metadata when moved or renamed inside a root.
- **Metadata scraping and Kodi NFO write-back.** Scrape metadata from the official DMM/FANZA GraphQL source (with JavDB as a text-only fallback), fetch unwatermarked official landscape covers (`fanart.jpg`) and actor avatars (`.actors/`), preview additive-only changes in an in-page panel, and write `movie.nfo` and `fanart.jpg` back to each work's cloud folder. Replaced files move to Trash and are never permanently deleted; interrupted writes resume from the step where they stopped. Existing `movie.nfo` files import automatically.
- **Entity views and multi-dimension filtering.** Browse **Works**, **Actors**, **Series**, **Studios**, **Tags**, and **Lists** (manual collections) in one Library page. Filter by multiple actors and tags (AND) with live counts, open entity pages with stackable filters, and jump from any clickable metadata field on a work page.
- **Tag editing everywhere.** Add or remove tags inline on a work page (with two-row collapse, autocomplete, and optimistic rollback), batch-edit tags across selected works with coverage counts, and rename, merge, or delete tags globally; user-removed tags stay removed on later scrapes.

### Changed

- **Sidebar entry renamed to Library (影库).** Manual collections now live in the **Lists (片单)** segment inside Library while keeping all existing collection features.
- **Two-column work page layout.** On windows wider than 760 px, the cover sits on the left with metadata and actions on the right, and episodes sit full-width below so the first screen shows cover, metadata, and videos together.
- **Poster card states and import dialog polish.** Hover deepens the shadow without a border ring; selected and keyboard-focused cards use an inset ring that is never clipped; empty states centre vertically; the shared import dialog drops the redundant column header and location label.
- **README updated** for Library, with fresh screenshots showing the complete sidebar.

## [0.10.0] - 2026-12-13

### Added

- **One selection look on every list.** A selected row is tinted and its icon carries a blue check badge; clicking the icon toggles it. Every multi-select page (files, recent, starred, search, pinned, collections, trash, My shares, transfers, play history, archive preview) has a 全选 / 取消全选 button in the title row that covers every loaded row in the current filter.
- **Keyboard on every list:** Ctrl+A selects all, Delete runs the page's own remove action (the same one as the bottom bar), F2 renames a single selection where renaming exists. Esc and a click on empty space clear the selection.
- **Right-click menus on every list with row actions**, including play history and archive entries. Right-clicking a selected row keeps the selection; right-clicking another row selects only that row.
- **Pin from search results**, like everywhere else the same file appears. The Pinned page shows the size and date it knows instead of 「未知」.

### Changed

- **Actions answer at once everywhere.** Cancelling or removing transfers, cancelling shares and deleting play history now update the list in the same moment; on failure the rows come back with an error on the page.
- **Moving to trash behaves the same from every entry:** context menu, bottom bar and Delete all move at once and offer 撤销, instead of the menu asking first.
- **My shares:** a click selects a row, a double-click or Enter opens 分享详情; Shift-selecting a range works from the icon too.
- **One word per action:** 移到回收站, 取消分享 (as in the official client), 删除记录 for play history, and 重试 for every retry.
- **Same controls on every page:** 28 px refresh buttons, the compact sort icon in narrow windows on search too, one centred failure state with 重试, 16 px list insets (My shares no longer sits further in), and one light-red style for every destructive confirm button.

### Fixed

- Selecting all unfinished transfers and letting one finish no longer leaves the finished task in the selection and the delete dialog.
- Searching while the index has failed no longer shows 「没有匹配结果」 next to the failure.
- A failed move to trash from search results puts the hit back where it was.
- Closing a transfer menu with Esc returns focus to its row, and keyboard focus survives scrolling a long list away and back.
- Two trash moves of different files in quick succession both run (the second is no longer dropped).

## [0.9.0] - 2026-12-12

First stable release of the 0.9 line; it includes everything in 0.9.0-beta.1.

### Added

- **Transfer speed.** Every running download shows its own speed at the right end of its status line, and the total speed of the current queue (download or upload) appears next to 「未完成 / 已完成」 while something is running.

### Changed

- **Newest transfers on top.** New tasks appear at the top of the Transfers list instead of the bottom; the completed list is ordered by completion time, newest first. Progress updates never move a row.
- Pause all on a large queue updates the rows in one pass (2,500 tasks: about 12 ms instead of 620 ms).

### Fixed

- **Images without a server thumbnail show their picture.** When PikPak has no thumbnail for an image of 4 MiB or less (for example a work cover), the app reads the original once and caches it, so grids, covers and search no longer fall back to a folder icon. Videos and larger files are never downloaded for this.
- The 「已加入下载队列」 toast no longer flashes twice when a download is accepted.
- Deleting a 「未加入」 download no longer adds it back if the server accepts it late.
- Play history: clearing or deleting records is no longer undone by a reload that was already in flight, and a failed confirming read keeps the result; resuming uses the newest record of a file; filtered views fill short pages and keep the saved filter.
- Trash keeps its last list when the network fails, and My shares filters no longer show the 「全部」 list.
- Opening one folder no longer waits for a slow refresh of another folder.
- Opening a menu while another one is closing no longer loses keyboard focus, so Escape closes it.

## [0.9.0-beta.1] - 2026-12-12

### Added

- **Drag files from Explorer onto the window to upload them** into the folder you are viewing. A ring outlines the drop target and the files stay visible underneath.
- **Play history selection and delete.** Select records with the mouse or keyboard and delete them; Enter or double-click resumes playback.
- **Header buttons on every page.** Trash, My shares, Transfers and Play history get rectangular action buttons in the title row plus the same icon capsule as All files; selecting items never hides the page's own buttons.

### Changed

- **Actions respond instantly.** Download, pause, resume, retry and delete update the interface in the same frame; the slow work runs in the background and the row settles when it finishes. A download that cannot be added becomes a 「未加入（可重试）」 row with a retry button.
- **Pages no longer flash on first open.** Page code and the last page snapshots load while the app is idle, so the first visit to a page shows content straight away; cached thumbnails appear without fading in.
- **Completed downloads no longer raise a Windows notification.**
- **Thumbnails load sooner and more reliably**: known links load directly, slow tiles upgrade on a short schedule, and dead links are probed instead of retried blindly.
- An opened folder refreshes from the server after 250 ms instead of 1 s.

### Fixed

- Downloading a large folder no longer hangs on 「正在加入下载队列…」 (one listing instead of one request per file; 1,344 files in seconds).
- Tasks could stay in 「正在暂停」 forever after a stream error; transfer workers are now supervised and a crashed one fails its task instead.
- Transient upload failures are retried, and completed uploads appear in the open folder without a full reload.
- A failed download shows its error once (in the row and a toast) instead of three times.
- The app window could be scrolled out of place by keyboard focus; lists keep clear of the floating ball.
- On a work page, the facts line no longer touches the Play button row.
- WMV files play by their extension.

## [0.8.1-beta.2] - 2026-12-10

### Fixed

- **Changing sort or filter no longer blanks the page into "cannot read this folder".** The list now repaints from the local index under the new sort at once and revalidates from the network silently; if that revalidation stalls, the rows stay instead of falling into the retry error wall after 30 s.
- **Work covers no longer show a broken-image icon.** A cover image that fails to load is hidden behind the placeholder instead of painting the browser's broken glyph, and the cover steps down original → large → grid as designed. Empty thumbnail links from the server now expire after 5 minutes instead of locking a tile or cover out for an hour (the same image can serve fine again minutes later).

### Changed

- With debug logging on, folder reconciles and list requests now record which stage waited (scope lock / commit lock / commit), and the work-cover request reports its outcome, so the remaining live stall can be named in the next check.

## [0.8.1-beta.1] - 2026-12-10

### Fixed

- **Cold folder thumbnails no longer stall for seconds.** Thumbnail link batches (`files:batchGet`) are now split into chunks of at most 24 ids and 850 bytes of query: live logs showed every batch of 33+ ids being reset at the network level (3 retries, 4-10 s) while smaller batches succeeded, which left a freshly opened 1000-photo folder on placeholders for up to 10 s. A failed link refresh is also retried once as a shared batch instead of letting every visible tile fire its own single-id request.
- **Transfer page selection no longer hides select-all.** While rows are selected, the "N selected" capsule carries a select-all switch (on = everything visible selected, off = partial) at the right of the 未完成/已完成 filter row, matching the official client; the reserved row height keeps the list from moving when a selection starts. Clearing still works by blank click or Esc.

### Changed

- With debug logging on, a failed API request now also records its network error kind (connect / body / timeout / …) next to the timing line, so reset sources can be named in the next live check.

## [0.8.0] - 2026-12-10

### Added

- **My Shares, redesigned to match the official client.** Share details now shows a preview tile, the share status, a "view shared files" link, view / save / follower counts, the share link (shown from its start), the password and the validity. Picking a new validity saves at once. The list supports multi-select with select-all: copy several links (and passwords) in one go, or cancel several shares with one confirmation. Statuses read "Never expires", "Expires in N days", "Expired" and "Share cancelled".
- **Selection circles.** Files, Recent, Starred, search results, Trash and collection folders show a selection circle on every row and card, so several items can be selected with the mouse alone. The "N selected" summary sits in the page header and no longer covers the list; Trash keeps Refresh and Empty Trash while items are selected.
- **Sharp work covers.** A work's page now shows the folder's own cover image at full resolution (fading in over the thumbnail); a work without an image uses the large video-frame thumbnail. Poster walls and lists keep small thumbnails.

### Changed

- **Undo after delete keeps your place.** Undoing a move to Trash no longer reloads the folder: the page, scroll position and loaded pages stay, and the restored files slide back in where they were (a plain fade with reduced motion).
- **Recent shows what you added, not its contents.** When you add a folder, Recent lists the folder, not every file and subfolder inside it.
- **No blank flash when switching pages.** Switching between sidebar pages in grid view keeps the previous content until the new page is ready.
- File grids request the medium thumbnail size again, as the official desktop client does (0.7.0-beta.3 had switched to the small size).
- With debug logging on, the diagnostics log now records redacted timing lines for API requests, thumbnail loading, folder reconciles and change syncs.

### Fixed

- **Changes made in another client now show up.** A folder refresh that was discarded because of an unrelated local change is now retried, so files deleted or added elsewhere appear without first having to fail an operation on them.
- **Pages stuck on "Loading", live change updates and the Play history cache.** Three app commands (live drive changes, forced sync, Play history snapshot) were blocked by the app's permission list; they now work, so pages refresh on remote changes and Play history paints at once on start. A new check fails the build if a command is ever left out again.
- **Player:** after using a control such as the volume slider, the picture regains focus and the controls hide again when the mouse is still. While a video is still loading, the window bar with the close button is shown, and closing cancels the pending open.
- The share details window is centred and fits its content; the share link no longer hides its beginning.

## [0.8.0-beta.1] - 2026-12-10

### Changed

- Thumbnails of a folder you open now appear much sooner. The client no longer waits for a fresh thumbnail link before showing anything: thumbnails already on disk render at once, and the others wait only for their own link instead of the whole visible batch.
- Thumbnail links are remembered locally (like the official client), so reopening a folder after a restart usually needs no extra link request before images start loading. Links are cleared on sign-out and by "Clear local index cache", and never leave the local database.
- Missing thumbnail links are now requested in parallel batches instead of one batch after another.

### Fixed

- Restored a static architecture check that was failing because a test helper lived in the stream-proxy source file (tests moved to their own file; no behaviour change).

## [0.7.0-beta.3] - 2026-12-09

### Fixed

- Thumbnails that fail transiently (the CDN drops a connection during a heavy load burst) now retry a couple of times with a short back-off instead of staying blank until you scroll away and back.
- Files whose thumbnail link is empty or malformed (no thumbnail generated) now show the placeholder icon at once instead of being retried as a network failure, which previously left the tile blank and tied up a download slot for nothing.

### Changed

- Thumbnail fetch failures now record the real content-plane reason (CDN host, byte range, and whether it was a connect failure / read timeout / reset) in the diagnostics log, so a stuck tile can be told apart from a genuinely missing image.
- Thumbnails now load up to 32 at a time (was 8), and a download that is already in progress finishes and is cached even when you scroll it off-screen — so returning to a tile shows it at once instead of re-downloading it. A request that was only queued (not yet downloading) when you scroll away is still skipped, so off-screen images do not waste bandwidth.
- File grids now request the small thumbnail size (matching the official client's small tiles) instead of the medium one, cutting per-image bytes several-fold so a folder fills in much faster on limited bandwidth. The detail dialog and player film strip keep their own sizes.

## [0.7.0-beta.2] - 2026-12-09

### Fixed

- Files pages could stay stuck on "loading" indefinitely: two search-service paths held a shared lock across slow database writes (search-history recording and the end-of-rebuild patch replay), so every folder listing queued behind them until the write finished. Both now keep the lock off the storage I/O; a directory paints from the local index even while a large write or compaction runs.
- A file-listing request that never returns can no longer freeze the page: a 30 s watchdog releases the pending slot and shows the normal retry prompt (previously one hung request blocked every later refresh and load-more silently, forever).
- Thumbnails whose CDN source is genuinely missing no longer report a retryable "link expired" error forever: after one re-resolve the failure is classified as unreadable, so the grid shows the failed tile instead of looping retries.
- Stalled folder-list requests are now visible in the diagnostics log (per-request timing and error codes for the directory/facet list operations).

## [0.7.0-beta.1] - 2026-12-09

### Added

- Folder size in the details card: folders now show the total size of their descendants, summed from the local index (the same approach the official client uses), with an "约" prefix when the index coverage is partial.
- Click the video surface to toggle play/pause in the player (matching the space bar); clicks on controls are unaffected.
- Filmstrip `< >` arrows in both the image viewer and video player page through thumbnail groups without changing the current item; disabled at the ends and hidden when there is only one group. Drag-to-pan and wheel scroll are retained.

### Changed

- Details card no longer jumps in height while loading: the metadata rows (location / type / size / created / modified) render immediately from local data with skeleton placeholders, then fill in place. The preview tile is sized to its content (a compact square for folders and files without a thumbnail, a wide cover only for a real media thumbnail), the redundant file size/time subtitle was removed, and the metadata table is tighter and fully theme-token based.
- Player controls auto-hide delay shortened from 2500 ms to 1200 ms after the pointer stops.

### Fixed

- Details dialog height instability between the loading and loaded states.

### Removed

- Orphaned UIA-R1..R16 contract tests whose code was reverted; the UIA contrast/surface experiments described under 0.6.8-beta.1 were reverted before this release and are not included.

## [0.6.8-beta.1] - 2026-12-08

### Fixed

- Contrast and legibility on glass surfaces (`UIA-R1`, `UIA-R2`, `UIA-R6`): switched glass panel links and clipboard badges to `--color-accent-link` (`#0066cc`) with underlines on detail links; raised the minimum opacity floor of content, card, and elevated glass surfaces from `0.30` to `0.64` so text remains readable over dark custom wallpapers even at maximum transparency; migrated hardcoded context menu, clipboard badge, and collection poster scrim surfaces to design tokens with darkened scrim contrast.
- Confirmation dialog hierarchy and backdrop (`UIA-R3`, `UIA-R4`, `UIA-R5`): gave the Empty Trash / permanent delete confirmation button the destructive `.mp-btn--danger-tint` style matching other destructive alerts; hid the redundant top-right `✕` close button on `.mp-dialog-panel--alert` dialogs so Cancel and Escape are the sole exits; switched the default modal mask from a bright 3% white veil to a darkened `rgba(15, 23, 42, 0.22)` blurred backdrop and removed overridden dead mask rules.
- High-contrast mode, typography scale, hit targets, and motion polish (`UIA-R8`..`UIA-R12`): hid the background wallpaper (`--surface-wall-image-opacity: 0`) under both `prefers-contrast: more` and `data-high-contrast="true"`; normalized all `12.5px`/`13.5px` half-step font sizes to `12px`/`13px`; increased `.mp-view-toggle-btn` height from `26px` to `28px`; refined login error shake to 3 damped reversals with standard easing, unified portal and native dialog exit durations to `154ms`, replaced `clip-path` animation on the blurred selection bar with `translate + opacity`, and removed unused spring easing exports.

## [0.6.7-beta.1] - 2026-12-08

### Added

- Local multi-connection HTTP Range stream proxy (`127.0.0.1` loopback with opaque tokens) for `libmpv` direct video streams: uses a fast 1-byte `Content-Range` probe for instant startup, dedicated demand slots plus 5-way parallel 2 MiB sliding-window prefetching, immediate cancellation of stale prefetches on seek, strict `206` / `Content-Range` / length validation with retry, and automatic reuse of the app's pooled `ContentTransport` (including system/HTTP/SOCKS5 proxy rules), overcoming single-connection CDN throttling on high-bitrate original videos.

## [0.6.6-beta.1] - 2026-12-08

### Added

- Redacted `libmpv` playback diagnostics in the local rolling log: records stream host (`scheme://host` only, never path/query/tokens), start position, `file_loaded`, `playback_restart`, `end_file` reason/error codes, and `paused_for_cache` buffering stalls.

## [0.6.5-beta.1] - 2026-12-08

### Fixed

- Permanent thumbnail failure across the main workspace and image viewer filmstrip after browsing or opening the image viewer: fixed a doubly-linked list corruption bug in `MemLruCache::attach_newest` (`crates/core/src/thumbnails/service.rs`) where cache-hit promotion omitted updating `entry.previous`, causing eviction to panic and poison the `mem_cache` mutex (`PoisonError`) until app restart.

## [0.6.4-beta.1] - 2026-12-08

### Added

- Local diagnostic rolling file logger (`%APPDATA%\com.mypikpak.client.v2\logs\mypikpak.log`, ≤ 5 MB per file, up to 5 rotated files) with automatic secret redaction (URL query strings, `Bearer`, `token`, `password`, `cookie`, `authorization`) and a panic hook.
- Frontend-to-backend diagnostic bridge (`diagnostics_log_ui`) capturing unhandled `window.error`, `unhandledrejection`, IPC failures, and thumbnail `<img> onError` events from both workspace and viewer windows into the same timeline.
- New **Diagnostics & Logs** section in **Settings → About & Updates** with an **Open logs folder** button and a persistent **Verbose debug logging** toggle (records successful IPC latencies and thumbnail handle batch details on demand).

## [0.6.3-beta.1] - 2026-12-08

### Fixed

- Thumbnails stalling in Search (and Files) after switching to another sidebar page and returning: serialized `cancelThumbnails` before retry `dispatch` to prevent async Tokio IPC from cancelling newly issued retry handles, reset per-view `pending`/`retried`/`queried` bookkeeping on tab re-activation (`activationEpoch`), and wired `folderPreviews` into Search result folder cards.

## [0.6.2-beta.1] - 2026-12-08

### Changed

- Added a soft `24px` Liquid Glass top fade mask (`mask-image`) when scrolling under the pinned title row across all 12 workspace pages (All files, Recently added, Starred, Pinned, Search results, Trash, My shares, Playback history, Cloud tasks, Transfers, Duplicates, and Collections), eliminating the harsh horizontal clip edge while keeping `scrollTop = 0` untouched.

## [0.6.1-beta.1] - 2026-12-08

### Added

- Per-page context-aware blank-area right-click menus across every workspace page: Files (new folder / toggle view / refresh), Facets (toggle view / refresh), Collections (new collection / import from drive / toggle view / refresh), Trash (toggle view / refresh / empty trash), Cloud tasks (new cloud download / refresh), My shares (refresh), and Playback history (refresh / clear history).
- Recursive fallback cover resolution (`useRecursiveFolderCovers`) for collection folders whose nested subfolders have not yet been indexed in local `search_index_entries`, automatically populating local cache so outermost collection cards and nested container folders display covers.

### Changed

- Upgraded the single Work page to a widescreen cinema hero layout (`min(100%, 760px)` 16:9 cover on desktop, `640px` at 980px) with title, actions, video reels, and stills cleanly below.
- Unified all Collections main-canvas cards (overview collection cards, sub-collection cards, poster wall works/folders/loose videos) to desktop double-click (or `Enter`) to open/play and single-click to select/focus (sidebar tree, breadcrumbs, and hover play button remain single-click).
- Globally suppressed native browser/WebView2 right-click context menus across both the main window and standalone viewer/player window (preserving Cut/Copy/Paste inside editable inputs and textareas).

### Fixed

- Playback history thumbnails not rendering in desktop builds because raw `https://` `thumbnailUrl` values from PikPak events were blocked by WebView2 CSP before falling back to authenticated `mypikpak-thumb` handles.

## [0.6.0-beta.5] - 2026-12-08

### Changed

- Opening a subfolder inside a Collection in Poster view now renders `PosterWall` with work covers instead of plain folder icons, and exposes the Poster/List view toggle inside subfolders.
- Enlarged the single Work page hero cover from fixed `320px` to responsive `clamp(380px, 44%, 520px)` (`340px` below 1024px, up to `520px` stacked) while keeping all action buttons on one row.
- Collection cover resolution (`WorkService::summaries` & `useCinemaOverview`) now recursively walks up to 4 local subfolder levels (zero network requests) and loose media files so outermost collection cards and nested container folders display covers automatically.

### Fixed

- Grid view page/facet switches could clone the previous page's image cards as fading exit ghosts over the new page when `collectionEpoch` did not advance on snapshot restore (`FilesBody` `scopeKey` now includes `facet` and `parentId`, and `restoreFacetList` always advances `collectionEpoch`).
- Left-clicking blank canvas space did not dismiss the blank-area right-click context menu because `.mp-content-scroll` was treated as an interior anchor element (`DriveMenu` now supports `dismissOnAnchorClick` for context menus).

## [0.6.0-beta.4] - 2026-12-08

### Added

- Cloud drive search inside the Collections import dialog (powered by the local search index with debounce, pagination, folder location subtitles, cross-search selection retention, direct folder entry, and `Esc` to clear search first).
- Floating transfer bubble safe clear flow (`BUB-3`): hover-revealed single-row remove (`×`) and tab-scoped bulk `Clear…` with inline confirmation that distinguishes whether to also delete downloaded local files (never offered for upload-only queues per `TRF-D04`) or cloud files.

### Changed

- Overhauled the floating transfer bubble card (`BUB-3`) into a 376px 4-tab Liquid Glass summary (`Download | Upload | Cloud | Completed`) with active count badges, automatic active-tab selection on open, lightweight rows, and a single aggregated failure strip.
- Unified the `32px` frosted glass refresh button across all cloud-backed pages (All files, Recently added, Starred, History, Shares, Trash, Cloud tasks, Duplicates) and restyled the Cloud Tasks page to match workspace glass cards.
- Collections internal navigation (switching collections, entering sub-collections, returning via breadcrumbs, opening works/folders) now uses the shared `140ms` directional horizontal slide transition (`useLayoutEffect`).

### Removed

- Removed the technical "Stop watching" (`停止观察`) button from the Cloud Tasks page header.

### Fixed

- Playback history failing to load due to calling `GET /events` instead of `GET /drive/v1/events` and mishandling empty `{}`/`null` response payloads.
- One-frame page-switch afterimage ("残影") across workspace pages, file lists, settings, and collections by starting entrance animations in `useLayoutEffect` before first paint.
- Collections parent view showing the "This collection is still empty" placeholder and `0 items` even when sub-collections already exist; it now hides the empty state and displays the sub-collection count.
- Duplicates page "All types" (`全部类型`) filter chip text clipping, header control height alignment (`32px`), and blank-area right-click context menu now covering the full `.mp-content-scroll` canvas.

## [0.6.0-beta.3] - 2026-12-08

### Added

- Duplicate finder entry points inside Account & Security and Quota dialogs (zero main-window chrome disruption), plus parallel 8-way backend verification.
- Batch rename presets ("Clear brackets", "Episode S01E01", "Find & Replace"), auto-expanding added rules, character-level diff highlights, per-row exclude checkboxes, double-click inline manual editing, and chain-safe topological ordering.
- Per-account persisted summary snapshot cache for Account & Security and sidebar storage quota (`STU-B04`), eliminating first-open stutter.
- Instant player window open with immediate window-scoped thumbnail cover before network stream resolution (`VWR-B17a`), plus a fix for hidden warm-window `requestAnimationFrame` throttling.

### Changed

- Restyled Duplicates page to full-width workspace layout with Liquid Glass cards, floating centered cleanup pill, shared `PageHeader`, `FilterChips`, `SegmentedControl`, `Select`, and `IconButton` controls.
- Restyled Batch Rename dialog with shared `Checkbox` and `SegmentedControl` controls, single-row 5-button add bar, subtle preset chips, hover-revealed row reorder buttons, and theme design tokens (`UI-R67`).
- Player bottom bar now keeps the volume slider permanently visible and shows a dark glass buffering indicator during seek/cache stalls; round-trip quality switches handle longer timeouts cleanly.
- Settings modal now shows a loading skeleton on first open and uses the shared non-overshooting view-switch entrance animation.

### Fixed

- Windows clipboard monitoring heap corruption crash (`0xc0000374` in `wtdccm.dll`) by dispatching clipboard reads on a dedicated STA thread with serialization and sequence-number short-circuiting.
- Clicking the clear (`×`) button in the search bar did not reliably return to the All Files home root when inside a subfolder or after opening a search hit.
- Thumbnails could stop loading after browsing folders and switching to/from search due to stale retry/query flags, cross-view cancellation of cached handles, reused error handles, and non-fatal `prepare_batch` link-refresh failures aborting the batch.

## [0.6.0-beta.2] - 2026-12-07

### Changed

- Recently added and Starred no longer show a redundant location row beneath the page title at root, matching All files (subfolders opened inside either tab still show breadcrumbs).
- Switching between grid and list views now uses one symmetric, non-overshooting fade-and-slide transition (no `scale` transform) across every page, including Collections.
- Clicking any non-interactive blank area across the workspace shell now clears the current selection (including Transfers and Collections poster wall / folder browse).
- Unified compact confirmation alerts (delete collection, trash from collection, duplicate cleanup, permanent delete / empty trash, remove cloud task, revoke share, clear history, sign-out / window-close guard, clear thumbnail cache) to a borderless macOS-style alert card with equal-width action buttons.

### Fixed

- The "N selected" pill overlapped the sort dropdown and view toggle in the title row; it now sits cleanly below the title row controls.
- Switching from grid view to list view on long pages (such as Recently added) could leave rows incomplete until scrolling the mouse wheel.
- Rapidly clicking previous/next in the image viewer or media player could race event re-subscription against the active step command, freezing or closing the viewer session and re-issuing duplicate thumbnail/prefetch downloads.
- Navigating from a grid-view page/folder/collection to a list-view destination could clone the previous view's cards as fixed exit ghosts collapsing upward and stack vertical view-switch motion on top of horizontal navigation.

## [0.6.0-beta.1] - 2026-12-07

0.5.0-beta.1 was never published on GitHub; this release also carries everything listed under it.

### Changed

- Title rows: sort, view and page controls sit at the right edge of the row and stay put; the title uses all the space before them and is only cut off when the row is full (replaces the fixed title width from 0.5.0-beta.1). Applies to every page; long collection titles stay on one line.
- The path line under a folder title uses the rest of the row for the current folder instead of cutting it at 240 px. At the drive root the redundant "Cloud drive / Root" line is gone.
- Narrow windows (1120 px and below): Upload stays on the toolbar; Cloud download and New folder move into 「···」 (only on pages that have that menu); sort is a one-click icon on the title row.
- Settings › Download to PC: the default folder can use up to 520 px and is shortened in the middle, so its last folder name stays visible; the full path is in the tooltip.
- The image viewer and player title runs up to the window buttons.
- Remove download records: "Also delete local files" is a single line that is always available. Completed downloads that are provably ours are deleted; files whose ownership cannot be confirmed are kept and named in the notice; paused or failed tasks are removed with their partial files.
- Checkboxes follow the theme colours, line up with their first text line, and only the box fades when disabled.
- The Transfers queue switch (PC download / Local upload) is a segmented control with equal halves.
- No visible "Signed in" toast after sign-in (screen readers still hear it once).
- Trash, Cloud tasks and My shares share the same refresh button.
- Trash list cells show "—" for unknown values (tooltip "Unknown").
- My shares at narrow widths gives the name column the space of the hover-only action column.
- Backend hardening (BA-01..22): database reads never wait behind the single writer, your own actions go ahead of background indexing, steadier network retries and timeouts, cache cleared on account switch, release build profile tuned.

### Fixed

- The folder picker (restore, upload, extract and cloud download destinations) could stay on "Loading folders…".
- Escape did not close the Details dialog after switching pages.
- Clicking "Download to PC" again for the same selection while its dialog was closing made the dialog disappear.
- The Remove download records and Download to PC dialogs stretched to almost the full window height.
- Shared folders in My shares showed a document icon.
- A possible crash in the video player when closing it during playback (libmpv), and a focus-handling race in the workspace window.

## [0.5.0-beta.1] - 2026-12-06

### Added

- Import into a collection (`COL-4`): inside a collection, "Import…" opens a cloud-drive browser. Pick files and folders across several folders (a folder is added as one item); items already in the collection are marked. An empty collection offers "Import from cloud drive…".
- Every action in the selection bar is also in the right-click menu of the same page (`UX-04-R2`).

### Changed

- Covers are landscape (16:9) on the poster wall, the work page and the collections overview. Wide images fill the frame; portrait, square and very wide images show in full over a blurred copy of themselves. Automatic covers now prefer landscape art (fanart, backdrop, stills).
- The selection bar is back to icon-only buttons, with the "N selected" pill at the top right (`UX-04-R1`).
- Long page titles are cut off at a fixed width, so the sort and view controls stop moving (`HDR-1`).
- "Add to collection" in the context menu: line icon, no ellipsis on the submenu entry, opens on hover, and sits beside the menu instead of overlapping it.
- Pinned and starred badges sit together at the top right of a card.
- The settings dialog header is back to its earlier layout; the selection highlight has no white top edge; the "Free up space" entry on the account card is removed.
- The sidebar and settings selection highlight slides again when you switch (it stopped animating in 0.3.0-beta.1).
- "Loading next page…" no longer appears under lists.
- Trash uses the same grid/list switch as other pages.

### Fixed

- Adding items to a collection from another page now shows up in Collections without reloading.
- Deleting the last item in Trash shows "Trash is empty" at once.
- From a folder opened in search results, "All files" returns to the root.
- Switching quickly to Starred could flash a white circle at the top-left of the window.
- Collection membership badges are looked up in one query per 500 items.

## [0.4.0-beta.1] - 2026-12-06

### Added

- Film library in Collections (`COL-3`): opening a folder stays inside the collection. Folders with videos open as a work page with a blurred-poster backdrop, the poster, facts, "Also in" links to other collections, Continue playing, the episode list with progress and subtitle tags, stills and other files. Collections show a poster wall. Posters are picked automatically from the image in each work folder (name similarity, poster/cover keywords, portrait shape), and you can choose one with "Set as cover". New DB migration 0022.
- Automatic subtitles (`VWR-B19`): every video opened in the app loads a subtitle by itself, in the official client's order: your last choice for that video, a Chinese embedded track or a same-name file, the first embedded track, then Chinese-tagged and other paired files. The subtitle menu groups Embedded / Same folder / Subtitle library / Local file and remembers Off. GBK/GB18030 `.srt` files decode correctly. New DB migration 0021.
- Play history follows the official client (`HIST-SYNC`): history and resume positions come from your PikPak account's play events, so progress is shared with the official client. Opening a video from anywhere resumes where you stopped.

### Changed

- Play history lists videos only; page titles no longer show an item count under them; the settings dialog is 484 px tall; clicking a sidebar entry clears the search (`FB-1`).
- The collection header shows the number of items.

### Fixed

- "Find duplicates in this folder" no longer slows down sharply on large folders.

## [0.3.0-beta.1] - 2026-12-06

### Added

- Duplicate finder (`DEDUP-1`): groups files with identical content from the local index (about 2 s for 1 M files), with a keep policy that never removes starred files or files in a collection; when two or more copies are protected you choose which to keep. Needs a one-time index rebuild (DB migration 0020).
- Batch rename (`RENAME-1`): rename many files at once with a live preview, undo and retry of failed items.
- Proxy for release builds (`PROXY-1`): system proxy, no proxy, HTTP or SOCKS5, configurable in Settings.
- Collections hierarchy (`COL-2`): nested collections with drag to move, manual order, safe delete with undo, quick "Add to collection" from the context menu, membership badges and a collapsible collections sidebar.

### Changed

- Play history is one grouped list (Today / Yesterday / Last 7 days / Earlier) with thumbnails and filters.
- Interface consistency pass (`UI-POLISH-1/2`): one shared page header, icon buttons with tooltips, one date format across lists and details, shared loading indicator, native download-confirm and delete-transfer dialogs, destructive confirmations use the outcome verb instead of a red button.
- Selection bar shows the selected count and clear button in one place; context menus list Open first and use one icon style.
- Row actions on Transfers and My shares appear on hover or keyboard focus; Delete and Revoke move into the row's "…" menu.
- Faster history and folder first paint after start (read pool, keyset paging, persisted first page).

### Fixed

- Failed transfers show the reason under the name without clipping the row.
- The navigation indicator follows window resizes; entry icons are consistent across pages.
- Image viewer captions meet the 4.5:1 contrast minimum.

### Removed

- WebDAV and the Labs settings category.

## [0.2.0] - 2026-12-03

### Added

- More sign-in methods: email/phone + password, phone verification code, QR code scan, Facebook and Apple — alongside the existing Google sign-in.
- Local multi-level collections (`COL-1`): split-view collections tree, multi-select picker with search & inline creation, and strict separation between removing from a collection (local-only with undo) and moving cloud files to trash.
- Local pins (`PIN-1`): pin any folder or file to the sidebar and top of its folder with automatic rename/move/trash sync.
- Clipboard smart detection & preview dialogs (`CLIP-1/2/3`) for PikPak share links and magnet links, plus optional Windows `magnet:` browser protocol registration (`MAG-1`).
- Enhanced floating bubble (`BUB-2`): full scrollable task lists, live progress percentages, multi-select delete (with optional cloud file deletion) and bulk clear.
- 4 new built-in wave wallpapers (`WALL-1`, `paper-layers` default), all optimized as WebP.

### Changed

- Release builds use an independent Windows credential name, so dev and release logins no longer share credentials.
- Large-folder & full-stack performance (`PERF-R7`, `PERF-R8`, `PERF-R9`): covering preview index, lazy viewport folder covers, local folder paging, thumbnail viewport debounce, `folder_stats` cache, 30 s reconcile cooldown, list virtualization, `WorkspacePages` zero-rerender isolation during background transfers, lazy route splitting, viewer background image pre-decoding, foreground QoS gate for background indexing, and 60 s streaming descriptor caching.

### Fixed

- Enqueueing downloads or uploads stays on the current page with in-place toast feedback instead of jumping to Transfers (`UX-1`).
- Viewer/player download and star actions run silently without stealing main-window focus or switching pages; archive preview returns to its origin page on close.
- Cloud download progress bars now display percentages and animate while queued/resolving at 0%.

## [0.1.0] - 2026-12-01

First release of the Rust rewrite: a lightweight, local-first PikPak client for Windows.

### Added

- Local first: Folders, Recent and Starred open from a local index, then check with the server in the background. Your own changes appear immediately.
- Instant search: a full-text index covers your whole drive (about 175 ms for 1–2 character queries over about 1 M files).
- Built-in player: libmpv with hardware decoding, resume, quality switching, subtitles and a film strip.
- Files: grid/list views, multi-select, star/move/copy/rename.
- Trash; transfers with resume; cloud downloads (magnet/URL); sharing; archive preview and extraction; storage usage in the sidebar.
- Lightweight and private: 38 MB installer, about 130 MB installed; no telemetry or crash reporting.

### Fixed

- Startup no longer fails with "无法加载应用能力" (capability loading).
- Release builds connect to PikPak through the installed official client's parameters.
- Closing the main window quits the app.
- Switching between the sign-in and main windows keeps size, position and maximized state.
- Signing out really signs out: the authorization window no longer keeps a web login (InPrivate).

[Unreleased]: https://github.com/chuansao258-888/MyPikPak/compare/rust-v0.1.0...HEAD
[0.1.0]: https://github.com/chuansao258-888/MyPikPak/releases/tag/rust-v0.1.0
