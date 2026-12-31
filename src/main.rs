//! Wisp Study: a local-first literature library. Collect papers, organise
//! them with tags and custom fields, preview PDFs and ask questions over a
//! library. The engine is `wisp_core` (crates/core, no GPUI); this crate is
//! the GPUI application.
#![cfg_attr(all(target_os = "windows", not(debug_assertions)), windows_subsystem = "windows")]

#[macro_use]
mod i18n;
#[macro_use]
mod app;
mod answer_files;
mod asked;
mod autoscroll;
mod book;
mod assets;
mod chat_run;
mod chat_state;
mod commands;
mod exporting;
mod complete_many;
mod fetch;
mod immersed;
mod importing;
mod listening;
mod menus;
mod modal;
mod paper_files;
mod place;
mod places;
mod frames;
mod windows;
mod play;
mod plugin_runtime;
mod tex_page;
mod write_tex;
mod plugins;
mod provider_draft;
mod screen_run;
mod roundtrip;
mod sharing;
mod shelve;
mod signing;
mod sorting;
mod viewers;
#[cfg(debug_assertions)]
mod dev;
mod background;
mod bell;
mod bulletin_shelf;
mod bulletins;
mod carry;
mod chat;
mod cite;
mod cite_card;
mod cite_check;
mod cite_graph;
mod cite_note;
mod cite_styles;
mod citing;
mod comments;
mod compare;
mod context;
mod custom;
mod default_reader;
mod layout_model;
mod derive;
mod detail;
mod diagram;
mod extract;
mod facing;
mod facing_look;
mod facing_pdf;
mod figures;
mod pdf_figures;
mod pdf_mode;
mod toolbox;
mod file_translate;
mod compress;
mod convert;
mod to_svg;
mod layouts;
mod leafing;
mod loaded;
mod media;
mod filing;
mod floating;
mod folds;
mod follow;
mod formula;
mod glossary;
mod dialogs;
mod draft;
mod explore;
mod explore_detail;
mod explore_library;
mod referee;
mod roundtable;
mod roundtable_ledger;
mod roundtable_report;
mod werewolf;
mod guandan;
mod lan_table;
mod stage;
mod references;
mod audit;
mod audit_compare;
mod audit_desk;
mod audit_ground;
mod audit_handed;
mod audit_like;
mod audit_pictures;
mod audit_replot;
mod audit_where;
mod elsewhere;
mod excerpts;
mod guide;
mod groups;
mod hidden;
mod home;
mod habit;
mod input;
mod library;
mod library_find;
mod manuscripts;
mod write_figures;
mod markdown;
mod mascot;
mod mcp_server;
mod memo;
mod memory;
mod tidy;
mod mention;
mod mindmap;
mod nap;
mod notes;
mod notify;
mod offer;
mod open_file;
mod outside;
mod palette;
mod pdf;
mod picture;
mod player;
mod read_aloud;
mod reader;
mod reading;
mod reflect;
mod remote;
mod phone_files;
mod phone_podcast;
mod retractions;
mod revise;
mod rows;
mod tracking;
mod screen;
mod screen_confirm;
mod screen_learn;
mod screen_record;
mod screen_single;
mod screen_titles;
mod searches;
mod scrollbar;
mod select;
mod settings;
mod settings_find;
mod shortcuts;
mod theme;
mod tour;
mod tutorial;
mod collected;
mod notebook;
mod written;
mod talks;
mod tag_form;
mod tag_list;
mod own_colors;
mod tagging;
mod templates;
mod transfer;
mod translate;
mod ui;
mod updater;
mod voice;
mod works;
mod write;
mod write_flow;
mod write_find;
mod write_seek;
mod write_read;
mod write_row;
mod write_turn;
mod write_whole;
mod write_agent;
mod write_about;
mod write_assist;
mod write_paint;
mod write_cite;
mod write_mention;
mod write_facing;
mod write_discuss;
mod write_translate;
mod write_source;
mod zotero_since;

use gpui::*;

pub(crate) const APP_ID: &str = "com.wisp.study";

fn main() {
    #[cfg(target_os = "windows")]
    if background::hand_over() { return }
    let app = Application::new().with_assets(assets::Assets);
    // 查询 (macOS: a tap with three fingers, or a force click) finds the word under the pointer in any text as a
    // text being written is cut, so a run of Chinese comes apart into its words.
    gpui::set_look_up_words(wisp_core::selection::word);
    background::on_reopen(&app);
    // macOS hands a file over (打开方式 › Wisp Study, a PDF dropped on the Dock icon) as an address, maybe
    // before the window is there: it waits in the channel until the workspace listens (`open_file.rs`). So does a
    // `wisp-study://` link an agent outside wrote.
    let (handed, inbox) = async_channel::unbounded::<Vec<std::path::PathBuf>>();
    app.on_open_urls(move |urls| {
        let paths: Vec<_> = urls.iter().filter_map(|url| open_file::handed_of(url)).collect();
        if !paths.is_empty() { handed.try_send(paths).ok(); }
    });
    app.run(|cx: &mut App| {
        background::install(cx);
        // What the app was started with: on the command line, or, macOS, handed over while it started.
        let mut named = open_file::from_args();
        while let Ok(paths) = inbox.try_recv() { named.extend(paths) }
        windows::open_first(named, inbox, cx);
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() { cx.quit() }
        })
        .detach();
        // A scripted debug start must not take the keyboard from whatever the user is doing.
        if wisp_core::settings::env("DEV").is_none() { cx.activate(true) }
    });
}
