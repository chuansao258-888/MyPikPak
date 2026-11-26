use std::ffi::CString;
use std::os::raw::{c_char, c_int, c_void};

use mypikpak_desktop::platform::mpv::ffi::{
    MPV_EVENT_NONE, MPV_EVENT_PROPERTY_CHANGE, MPV_FORMAT_FLAG, MPV_FORMAT_NODE,
    MPV_FORMAT_NODE_ARRAY, MPV_FORMAT_STRING, MpvEvent, MpvEventProperty, MpvNode, MpvNodeList,
    MpvNodeUnion,
};

use super::fake_ffi::{FakeHandleState, FakeTrackSpec, keep_box};

pub fn set_prop_event(
    g: &mut FakeHandleState,
    out: &mut MpvEvent,
    name: CString,
    format: c_int,
    data: *mut c_void,
) {
    out.event_id = MPV_EVENT_PROPERTY_CHANGE;
    g.last_cstrings.push(name);
    let name_ptr = g.last_cstrings.last().unwrap().as_ptr();
    out.data = keep_box(
        g,
        MpvEventProperty {
            name: name_ptr,
            format,
            data,
        },
    );
}

pub fn none_event() -> MpvEvent {
    MpvEvent {
        event_id: MPV_EVENT_NONE,
        error: 0,
        reply_userdata: 0,
        data: std::ptr::null_mut(),
    }
}

pub fn build_track_list_event(
    g: &mut FakeHandleState,
    out: &mut MpvEvent,
    items: &[FakeTrackSpec],
) {
    // Pointers into `last_nodes`/`last_node_lists` are taken while more
    // elements are still pushed below; reserve so the Vecs never reallocate
    // and leave those pointers dangling (max fields: id/type/title/lang/
    // selected/external, plus one outer node per item and the array lists).
    g.last_nodes.reserve(items.len() * 7);
    g.last_node_lists.reserve(items.len() + 1);
    let mut item_nodes = Vec::new();
    for item in items {
        let mut pairs: Vec<(&str, MpvNode)> = Vec::new();
        for (k, v) in [
            ("id", item.id.as_str()),
            ("type", item.kind.as_str()),
            ("title", item.title.as_str()),
        ] {
            g.last_cstrings.push(CString::new(v).unwrap());
            let ptr = g.last_cstrings.last().unwrap().as_ptr() as *mut c_char;
            pairs.push((
                k,
                MpvNode {
                    u: MpvNodeUnion { string: ptr },
                    format: MPV_FORMAT_STRING,
                },
            ));
        }
        if let Some(ref lang) = item.lang {
            g.last_cstrings.push(CString::new(lang.as_str()).unwrap());
            let ptr = g.last_cstrings.last().unwrap().as_ptr() as *mut c_char;
            pairs.push((
                "lang",
                MpvNode {
                    u: MpvNodeUnion { string: ptr },
                    format: MPV_FORMAT_STRING,
                },
            ));
        }
        for (k, flag) in [("selected", item.selected), ("external", item.external)] {
            pairs.push((
                k,
                MpvNode {
                    u: MpvNodeUnion {
                        flag: if flag { 1 } else { 0 },
                    },
                    format: MPV_FORMAT_FLAG,
                },
            ));
        }
        let mut keys_ptrs = Vec::new();
        let start_val = g.last_nodes.len();
        for (k, v) in pairs {
            g.last_cstrings.push(CString::new(k).unwrap());
            keys_ptrs.push(g.last_cstrings.last().unwrap().as_ptr() as *mut c_char);
            g.last_nodes.push(v);
        }
        g.last_ptr_arrays.push(keys_ptrs);
        let keys_ptr = g.last_ptr_arrays.last_mut().unwrap().as_mut_ptr();
        let vals_ptr = g.last_nodes[start_val..].as_mut_ptr();
        g.last_node_lists.push(MpvNodeList {
            num: (g.last_nodes.len() - start_val) as c_int,
            values: vals_ptr,
            keys: keys_ptr,
        });
        let map_list_ptr = g.last_node_lists.last_mut().unwrap() as *mut MpvNodeList;
        item_nodes.push(MpvNode {
            u: MpvNodeUnion { list: map_list_ptr },
            format: 8,
        });
    }
    let start = g.last_nodes.len();
    g.last_nodes.extend(item_nodes);
    let arr_vals = g.last_nodes[start..].as_mut_ptr();
    g.last_node_lists.push(MpvNodeList {
        num: items.len() as c_int,
        values: arr_vals,
        keys: std::ptr::null_mut(),
    });
    let arr_ptr = g.last_node_lists.last_mut().unwrap() as *mut MpvNodeList;
    let root_ptr = keep_box(
        g,
        MpvNode {
            u: MpvNodeUnion { list: arr_ptr },
            format: MPV_FORMAT_NODE_ARRAY,
        },
    );
    g.last_cstrings.push(CString::new("track-list").unwrap());
    let name_ptr = g.last_cstrings.last().unwrap().as_ptr();
    out.event_id = MPV_EVENT_PROPERTY_CHANGE;
    out.data = keep_box(
        g,
        MpvEventProperty {
            name: name_ptr,
            format: MPV_FORMAT_NODE,
            data: root_ptr,
        },
    );
}
