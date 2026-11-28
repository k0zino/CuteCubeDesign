#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod canvas;
mod pack_page;
mod skin_page;
mod texture_preview;
mod ui;

use adw::prelude::*;
use gtk::{gdk, gio, glib};
use std::{
    cell::{Cell, RefCell},
    path::PathBuf,
    rc::Rc,
    time::Duration,
};

#[cfg(target_os = "macos")]
const PRIMARY: gdk::ModifierType = gdk::ModifierType::META_MASK;
#[cfg(not(target_os = "macos"))]
const PRIMARY: gdk::ModifierType = gdk::ModifierType::CONTROL_MASK;

fn main() -> glib::ExitCode {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--version")) {
        println!("CuteCubeDesign {}", env!("CARGO_PKG_VERSION"));
        return glib::ExitCode::SUCCESS;
    }
    #[cfg(windows)]
    setup_windows_runtime();
    let smoke = std::env::args().any(|arg| arg == "--smoke");
    let flags = gio::ApplicationFlags::HANDLES_COMMAND_LINE
        | if smoke {
            gio::ApplicationFlags::NON_UNIQUE
        } else {
            gio::ApplicationFlags::empty()
        };
    let embedded = std::env::var_os("CUTECUBE_DESIGN_IMPORT").is_some();
    let id = if embedded {
        "art.cutecube.Design.Embedded"
    } else {
        "art.cutecube.Design"
    };
    let app = adw::Application::new(Some(id), flags);
    let pages = Rc::new(RefCell::new(
        None::<(adw::ApplicationWindow, adw::ViewStack)>,
    ));
    let failure = Rc::new(Cell::new(false));
    let args: Vec<String> = std::env::args().collect();
    let result = failure.clone();
    app.connect_command_line(move |app,command|{
        let args=command.arguments();
        let pack=args.get(1).is_some_and(|arg|arg=="pack" || arg=="--pack");
        let page=if pack {"pack"}else{"skin"};
        if let Some((window,stack))=pages.borrow().as_ref().filter(|(window,_)|window.is_visible()) {
            stack.set_visible_child_name(page);
            window.present();
            return glib::ExitCode::SUCCESS;
        }
        let temp=if smoke {tempfile::tempdir().ok()}else{None};
        let directory=temp.as_ref().map(|temp|temp.path().to_path_buf())
            .or_else(||std::env::var_os("CUTECUBE_DESIGN_DATA").map(PathBuf::from))
            .unwrap_or_else(||glib::user_data_dir().join("cutecube-design"));
        if let Err(error)=std::fs::create_dir_all(&directory) {
            eprintln!("无法创建草稿目录 {} · {error}",directory.display());
            return glib::ExitCode::FAILURE;
        }
        style();
        let skin=skin_page::SkinPage::new(&directory);
        let pack=pack_page::PackPage::new(&directory);
        let stack=adw::ViewStack::new();
        stack.add_titled_with_icon(&skin.root,Some("skin"),"皮肤","avatar-default-symbolic");
        stack.add_titled_with_icon(&pack.root,Some("pack"),"材质包","applications-graphics-symbolic");
        stack.set_visible_child_name(page);
        let header=adw::HeaderBar::new();
        let switcher=adw::ViewSwitcher::builder().stack(&stack).policy(adw::ViewSwitcherPolicy::Wide).build();
        header.set_title_widget(Some(&switcher));
        let label=ui::title("CuteCubeDesign","heading");
        header.pack_start(&label);
        let root=ui::column(0);
        root.append(&header);
        stack.set_vexpand(true);
        root.append(&stack);
        let window=adw::ApplicationWindow::builder().application(app).title("CuteCubeDesign").default_width(1070).default_height(720).content(&root).build();
        let a=skin.clone();let b=pack.clone();let saved=pages.clone();
        window.connect_close_request(move |_|{
            a.flush();
            b.flush();
            saved.borrow_mut().take();
            glib::Propagation::Proceed
        });
        *pages.borrow_mut()=Some((window.clone(),stack.clone()));
        window.present();
        if smoke {
            let app=app.clone();
            let failure=result.clone();
            let stage=Cell::new(0u8);
            let ticks=Cell::new(0u16);
            glib::timeout_add_local(Duration::from_millis(100),move ||{
                let _keep_temp=&temp;
                ticks.set(ticks.get()+1);
                let phase=stage.get();
                let visible=window.is_visible();
                let mapped=window.is_mapped();
                let skin_width=skin.canvas.area.width();
                let pack_width=pack.canvas.area.width();
                if ticks.get()>120 {
                    eprintln!("CuteCubeDesign GTK smoke check timed out: phase={phase} visible={visible} mapped={mapped} skin_width={skin_width} pack_width={pack_width}");
                    failure.set(true);
                    window.close();
                    app.quit();
                    return glib::ControlFlow::Break;
                }
                if phase==0 {
                    // A slow first font cache can delay the initial Quartz layout.
                    // Exercise the page only after its actual canvas has a size.
                    if !visible || skin_width==0 || stack.visible_child_name().as_deref()!=Some("skin") {
                        return glib::ControlFlow::Continue;
                    }
                    skin.canvas.start(Some((8,8)));
                    skin.canvas.finish();
                    skin.flush();
                    stack.set_visible_child_name("pack");
                    stage.set(1);
                    return glib::ControlFlow::Continue;
                }
                if pack_width==0 { return glib::ControlFlow::Continue; }
                let pack_result=pack.smoke();
                let works=pack_result.is_ok() && directory.join("skin.png").is_file();
                failure.set(!works);
                if works { println!("PASS CuteCubeDesign GTK skin editing, draft, texture list and ZIP export"); }
                else { eprintln!("CuteCubeDesign GTK smoke check failed: pack={pack_result:?}"); }
                window.close();
                app.quit();
                glib::ControlFlow::Break
            });
        }
        glib::ExitCode::SUCCESS
    });
    let code = app.run_with_args(&args);
    if failure.get() {
        glib::ExitCode::FAILURE
    } else {
        code
    }
}

fn style() {
    let Some(display) = gdk::Display::default() else {
        return;
    };
    #[cfg(target_os = "macos")]
    if let Ok(path) = std::env::current_exe() {
        if let Some(contents) = path.parent().and_then(std::path::Path::parent) {
            gtk::IconTheme::for_display(&display)
                .add_search_path(contents.join("Resources/share/icons"));
        }
    }
    let css = gtk::CssProvider::new();
    css.load_from_data(
        "
        .canvas { background-color: alpha(@window_fg_color, 0.06); border-radius: 14px; }
        .texture-label { font-family: monospace; font-size: 0.9em; }
        listview { background-color: transparent; }
        paned > separator { background-color: transparent; }
    ",
    );
    gtk::style_context_add_provider_for_display(
        &display,
        &css,
        gtk::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );
}

#[cfg(windows)]
fn setup_windows_runtime() {
    // Windows serializes process environment access. GTK is initialized below.
    if let Ok(exe) = std::env::current_exe() {
        if let Some(directory) = exe.parent() {
            let share = directory.join("share");
            if share.is_dir() {
                unsafe {
                    std::env::set_var("XDG_DATA_DIRS", &share);
                    std::env::set_var("GSETTINGS_SCHEMA_DIR", share.join("glib-2.0/schemas"));
                }
            }
        }
    }
}
