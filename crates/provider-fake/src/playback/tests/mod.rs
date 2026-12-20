mod drive_tree;
mod guards;
mod history;
mod kit;
mod m8b;
mod scenarios;

#[test]
fn playback_fixture_keeps_every_row_and_the_auto_subtitles() {
    let rows = include_str!("../../../../../specs/fixtures/playback/media.tsv")
        .lines()
        .skip(1)
        .filter(|line| !line.trim().is_empty())
        .count();
    let mut fixture = super::PlaybackFixture {
        entries: super::PlaybackFixture::load(),
    };
    assert_eq!(fixture.entries.len(), rows, "every media row must load");
    super::subtitle::add_auto_fixture(&mut fixture);
    assert_eq!(fixture.entries.len(), rows + 3, "three auto subtitles");
}
