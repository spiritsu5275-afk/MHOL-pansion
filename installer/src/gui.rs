//! Native zero-dependency Windows GUI for MHOL-pansion Installer v1.2 (Win32 API FFI).
//! Double-clicking `mhol-pansion-installer.exe` opens a clean bilingual desktop window with:
//! - English / 简体中文 live toggle
//! - EN Standalone (auto MIT 0-mhgu-sdk + load_order + DE check) vs CN Ecosystem mode
//! - Native folder browser dialogs for Legitimate MHOL Client & MHGU Target Folder
//! - Live MHGU platform / Forge / SDK / DE detection readout
//! - Module checkboxes + PC HD / Mobile Lite toggle + Force Rebuild checkbox + live install log
#![cfg(windows)]
#![allow(non_snake_case, non_camel_case_types)]

use crate::gu_detect::{auto_discover_candidates, inspect_target};
use crate::install::{execute_install_with_log, InstallMode, InstallPlan, Lang, TextureQuality};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::Mutex;

type HWND = *mut c_void;
type HINSTANCE = *mut c_void;
type HMENU = *mut c_void;
type HFONT = *mut c_void;
type HBRUSH = *mut c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type UINT = u32;
type DWORD = u32;
type BOOL = i32;

const WS_OVERLAPPEDWINDOW: DWORD = 0x00CF0000;
const WS_VISIBLE: DWORD = 0x10000000;
const WS_CHILD: DWORD = 0x40000000;
const WS_TABSTOP: DWORD = 0x00010000;
const WS_GROUP: DWORD = 0x00020000;
const WS_BORDER: DWORD = 0x00800000;
const WS_VSCROLL: DWORD = 0x00200000;
const WS_CLIPCHILDREN: DWORD = 0x02000000;
const WS_EX_CLIENTEDGE: DWORD = 0x00000200;

const BS_PUSHBUTTON: DWORD = 0x0000;
const BS_DEFPUSHBUTTON: DWORD = 0x0001;
const BS_AUTOCHECKBOX: DWORD = 0x0003;
const BS_AUTORADIOBUTTON: DWORD = 0x0009;
const ES_AUTOHSCROLL: DWORD = 0x0080;
const ES_MULTILINE: DWORD = 0x0004;
const ES_READONLY: DWORD = 0x0800;

const WM_DESTROY: UINT = 0x0002;
const WM_COMMAND: UINT = 0x0111;
const WM_SETFONT: UINT = 0x0030;
const BM_GETCHECK: UINT = 0x00F0;
const BM_SETCHECK: UINT = 0x00F1;
const BST_CHECKED: WPARAM = 1;
const BST_UNCHECKED: WPARAM = 0;
const EM_SETSEL: UINT = 0x00B1;
const EM_REPLACESEL: UINT = 0x00C2;

const COLOR_BTNFACE: i32 = 15;
const IDC_ARROW: usize = 32512;
const SW_SHOW: i32 = 5;
const BIF_RETURNONLYFSDIRS: UINT = 0x0001;
const BIF_NEWDIALOGSTYLE: UINT = 0x0040;

const ID_LANG_EN: usize = 101;
const ID_LANG_ZH: usize = 102;
const ID_MODE_EN: usize = 103;
const ID_MODE_CN: usize = 104;
const ID_BROWSE_OL: usize = 105;
const ID_BROWSE_GU: usize = 106;
const ID_CHK_EST: usize = 107;
const ID_CHK_BEE: usize = 108;
const ID_CHK_AOI: usize = 109;
const ID_QUAL_HD: usize = 110;
const ID_QUAL_LITE: usize = 111;
const ID_CHK_FORCE: usize = 112;
const ID_INSTALL: usize = 113;

#[repr(C)]
struct WNDCLASSW {
    style: UINT,
    lpfnWndProc: unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HINSTANCE,
    hIcon: *mut c_void,
    hCursor: *mut c_void,
    hbrBackground: HBRUSH,
    lpszMenuName: *const u16,
    lpszClassName: *const u16,
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: UINT,
    wParam: WPARAM,
    lParam: LPARAM,
    time: DWORD,
    pt_x: i32,
    pt_y: i32,
}

#[repr(C)]
struct BROWSEINFOW {
    hwndOwner: HWND,
    pidlRoot: *const c_void,
    pszDisplayName: *mut u16,
    lpszTitle: *const u16,
    ulFlags: UINT,
    lpfn: *const c_void,
    lParam: LPARAM,
    iImage: i32,
}

#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetModuleHandleW(lpModuleName: *const u16) -> HINSTANCE;
}
#[link(name = "user32")]
unsafe extern "system" {
    fn RegisterClassW(lpWndClass: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        dwExStyle: DWORD,
        lpClassName: *const u16,
        lpWindowName: *const u16,
        dwStyle: DWORD,
        x: i32,
        y: i32,
        nWidth: i32,
        nHeight: i32,
        hWndParent: HWND,
        hMenu: HMENU,
        hInstance: HINSTANCE,
        lpParam: *mut c_void,
    ) -> HWND;
    fn ShowWindow(hWnd: HWND, nCmdShow: i32) -> BOOL;
    fn UpdateWindow(hWnd: HWND) -> BOOL;
    fn GetMessageW(lpMsg: *mut MSG, hWnd: HWND, wMsgFilterMin: UINT, wMsgFilterMax: UINT) -> BOOL;
    fn TranslateMessage(lpMsg: *const MSG) -> BOOL;
    fn DispatchMessageW(lpMsg: *const MSG) -> LRESULT;
    fn DefWindowProcW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    fn PostQuitMessage(nExitCode: i32);
    fn SendMessageW(hWnd: HWND, Msg: UINT, wParam: WPARAM, lParam: LPARAM) -> LRESULT;
    fn SetWindowTextW(hWnd: HWND, lpString: *const u16) -> BOOL;
    fn GetWindowTextLengthW(hWnd: HWND) -> i32;
    fn GetWindowTextW(hWnd: HWND, lpString: *mut u16, nMaxCount: i32) -> i32;
    fn LoadCursorW(hInstance: HINSTANCE, lpCursorName: *const u16) -> *mut c_void;
    fn MessageBoxW(hWnd: HWND, lpText: *const u16, lpCaption: *const u16, uType: UINT) -> i32;
}
#[link(name = "gdi32")]
unsafe extern "system" {
    fn CreateFontW(
        cHeight: i32,
        cWidth: i32,
        cEscapement: i32,
        cOrientation: i32,
        cWeight: i32,
        bItalic: DWORD,
        bUnderline: DWORD,
        bStrikeOut: DWORD,
        iCharSet: DWORD,
        iOutPrecision: DWORD,
        iClipPrecision: DWORD,
        iQuality: DWORD,
        iPitchAndFamily: DWORD,
        pszFaceName: *const u16,
    ) -> HFONT;
}
#[link(name = "shell32")]
unsafe extern "system" {
    fn SHBrowseForFolderW(lpbi: *mut BROWSEINFOW) -> *mut c_void;
    fn SHGetPathFromIDListW(pidl: *const c_void, pszPath: *mut u16) -> BOOL;
}
#[link(name = "ole32")]
unsafe extern "system" {
    fn CoInitialize(pvReserved: *mut c_void) -> i32;
    fn CoTaskMemFree(pv: *mut c_void);
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn get_text(hwnd: HWND) -> String {
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; (len + 1) as usize];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), len + 1);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

fn set_text(hwnd: HWND, s: &str) {
    let w = wide(s);
    unsafe {
        SetWindowTextW(hwnd, w.as_ptr());
    }
}

fn is_checked(hwnd: HWND) -> bool {
    unsafe { SendMessageW(hwnd, BM_GETCHECK, 0, 0) == BST_CHECKED as isize }
}

fn browse_folder(owner: HWND, title: &str) -> Option<String> {
    let mut display = vec![0u16; 260];
    let title_w = wide(title);
    let mut bi = BROWSEINFOW {
        hwndOwner: owner,
        pidlRoot: null(),
        pszDisplayName: display.as_mut_ptr(),
        lpszTitle: title_w.as_ptr(),
        ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE,
        lpfn: null(),
        lParam: 0,
        iImage: 0,
    };
    unsafe {
        let pidl = SHBrowseForFolderW(&mut bi);
        if pidl.is_null() {
            return None;
        }
        let mut path_buf = vec![0u16; 1024];
        let ok = SHGetPathFromIDListW(pidl, path_buf.as_mut_ptr());
        CoTaskMemFree(pidl);
        if ok != 0 {
            let end = path_buf.iter().position(|&c| c == 0).unwrap_or(path_buf.len());
            Some(String::from_utf16_lossy(&path_buf[..end]))
        } else {
            None
        }
    }
}

#[derive(Default)]
struct UiHandles {
    hwnd: usize,
    lbl_title: usize,
    lbl_mode: usize,
    rad_mode_en: usize,
    rad_mode_cn: usize,
    lbl_ol: usize,
    edt_ol: usize,
    btn_ol: usize,
    lbl_gu: usize,
    edt_gu: usize,
    btn_gu: usize,
    lbl_status: usize,
    lbl_mods: usize,
    chk_est: usize,
    chk_bee: usize,
    chk_aoi: usize,
    lbl_qual: usize,
    rad_hd: usize,
    rad_lite: usize,
    chk_force: usize,
    btn_install: usize,
    edt_log: usize,
    lang_zh: bool,
    recipes_dir: PathBuf,
}

static UI: Mutex<Option<UiHandles>> = Mutex::new(None);

fn append_log(hwnd_log: HWND, line: &str) {
    let text = format!("{line}\r\n");
    let w = wide(&text);
    unsafe {
        let len = GetWindowTextLengthW(hwnd_log) as usize;
        SendMessageW(hwnd_log, EM_SETSEL, len, len as isize);
        SendMessageW(hwnd_log, EM_REPLACESEL, 0, w.as_ptr() as LPARAM);
    }
}

fn refresh_gu_status(ui: &UiHandles) {
    let gu = get_text(ui.edt_gu as HWND).trim().to_string();
    let msg = if gu.is_empty() {
        if ui.lang_zh {
            "状态：请选择 MHGURecomp / Ryujinx / Switch SD 目标目录".into()
        } else {
            "Status: Select your MHGURecomp / Ryujinx / Switch SD folder".into()
        }
    } else {
        match inspect_target(&PathBuf::from(&gu)) {
            Ok(t) => format!(
                "{}: {:?} | romfs={} | Forge={} | SDK={} | DE={}",
                if ui.lang_zh { "已识别环境" } else { "Detected" },
                t.platform,
                if t.romfs_dir.is_some() { "OK" } else { "No" },
                if t.has_forge { "OK" } else { "No" },
                if t.has_sdk { "OK" } else { "Auto" },
                if t.has_mhgu_de { "Yes (v6+ OK)" } else { "No" },
            ),
            Err(_) => {
                if ui.lang_zh {
                    "状态：目标路径不存在，请重新选择".into()
                } else {
                    "Status: Target path does not exist".into()
                }
            }
        }
    };
    set_text(ui.lbl_status as HWND, &msg);
}

fn apply_language(ui: &UiHandles) {
    let zh = ui.lang_zh;
    set_text(
        ui.hwnd as HWND,
        if zh {
            "MHOL-pansion v1.3 一键安装器 (直读原版 .ifs · 零原作资产 · 中英同步)"
        } else {
            "MHOL-pansion v1.3 One-Click Installer (Direct Retail .ifs · Zero-Asset · EN & CN)"
        },
    );
    set_text(
        ui.lbl_title as HWND,
        if zh {
            "MHOL-pansion 第一章 (星龙系 / 电甲虫&绯甲虫 / 葵盾蟹) · 兼容 MHGU-DE v6+"
        } else {
            "MHOL-pansion Chapter 1 (Estrellian / Lightenna / Gonngenn) · MHGU-DE v6+ Compatible"
        },
    );
    set_text(ui.lbl_mode as HWND, if zh { "安装模式:" } else { "Install Mode:" });
    set_text(
        ui.rad_mode_en as HWND,
        if zh {
            "英文开箱模式 (自动部署 MIT 0-mhgu-sdk + 排序 load_order.txt)"
        } else {
            "EN Standalone (Auto MIT 0-mhgu-sdk + load_order.txt + DE Check)"
        },
    );
    set_text(
        ui.rad_mode_cn as HWND,
        if zh {
            "中文生态模式 (纯内容包，保留现有 0-mhgu-sdk 不覆盖)"
        } else {
            "CN Ecosystem (Content-only, preserves existing 0-mhgu-sdk)"
        },
    );
    set_text(
        ui.lbl_ol as HWND,
        if zh {
            "本机合法 MHOL 2.0 客户端目录 (原版 .ifs / .pak / 已解包):"
        } else {
            "Legitimate Local MHOL 2.0 Client Folder (retail .ifs / .pak / unpacked):"
        },
    );
    set_text(
        ui.lbl_gu as HWND,
        if zh {
            "MHGU 目标目录 (MHGURecomp / Ryujinx / Switch SD):"
        } else {
            "Target MHGU Folder (MHGURecomp / Ryujinx / Switch SD):"
        },
    );
    set_text(ui.btn_ol as HWND, if zh { "浏览..." } else { "Browse..." });
    set_text(ui.btn_gu as HWND, if zh { "浏览..." } else { "Browse..." });
    set_text(ui.lbl_mods as HWND, if zh { "选择安装怪物模块:" } else { "Select Monster Modules:" });
    set_text(
        ui.chk_est as HWND,
        if zh {
            "星龙 / 祸星龙 / 灭星龙 (+ 零资产 m80 旧沙漠夜)"
        } else {
            "Estrellian / Calamity / Arbiter (+ Zero-Asset m80 Dunes Night)"
        },
    );
    set_text(
        ui.chk_bee as HWND,
        if zh {
            "电甲虫 & 绯甲虫 (含 MRS1 联机与超特双虫风暴)"
        } else {
            "Lightenna & Poikilos Lightenna (Co-op + EX Twin Storm)"
        },
    );
    set_text(
        ui.chk_aoi as HWND,
        if zh {
            "葵盾蟹 (含超特与 MRS1 联机同步)"
        } else {
            "Gonngenn Hermitaur (G3 + EX + Co-op Sync)"
        },
    );
    set_text(ui.lbl_qual as HWND, if zh { "贴图档位:" } else { "Texture Profile:" });
    set_text(ui.rad_hd as HWND, if zh { "PC 高清 (HD)" } else { "PC High-Res (HD)" });
    set_text(
        ui.rad_lite as HWND,
        if zh { "手机 / Switch 低显存 (Lite)" } else { "Mobile / Switch (Lite)" },
    );
    set_text(
        ui.chk_force as HWND,
        if zh { "强制重编译资产 (忽略增量缓存)" } else { "Force rebuild assets" },
    );
    set_text(
        ui.btn_install as HWND,
        if zh { "一键安装 / 更新 MHOL-pansion v1.3" } else { "Install / Update MHOL-pansion v1.3" },
    );
    refresh_gu_status(ui);
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: UINT, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_COMMAND => {
            let id = wparam & 0xFFFF;
            match id {
                ID_LANG_EN | ID_LANG_ZH => {
                    if let Ok(mut guard) = UI.lock() {
                        if let Some(ui) = guard.as_mut() {
                            ui.lang_zh = id == ID_LANG_ZH;
                            apply_language(ui);
                        }
                    }
                }
                ID_BROWSE_OL => {
                    let (edt, title) = {
                        let g = UI.lock().unwrap();
                        let ui = g.as_ref().unwrap();
                        (
                            ui.edt_ol as HWND,
                            if ui.lang_zh {
                                "选择合法 MHOL 2.0 客户端目录"
                            } else {
                                "Select Legitimate MHOL 2.0 Client Folder"
                            },
                        )
                    };
                    if let Some(dir) = browse_folder(hwnd, title) {
                        set_text(edt, &dir);
                    }
                }
                ID_BROWSE_GU => {
                    let (edt, title) = {
                        let g = UI.lock().unwrap();
                        let ui = g.as_ref().unwrap();
                        (
                            ui.edt_gu as HWND,
                            if ui.lang_zh {
                                "选择 MHGURecomp / 模拟器 / Switch 目录"
                            } else {
                                "Select MHGURecomp / Emulator / Switch Folder"
                            },
                        )
                    };
                    if let Some(dir) = browse_folder(hwnd, title) {
                        set_text(edt, &dir);
                        if let Ok(g) = UI.lock() {
                            if let Some(ui) = g.as_ref() {
                                refresh_gu_status(ui);
                            }
                        }
                    }
                }
                ID_INSTALL => {
                    let (plan_res, log_hwnd, zh) = {
                        let g = UI.lock().unwrap();
                        let ui = g.as_ref().unwrap();
                        let ol = get_text(ui.edt_ol as HWND).trim().to_string();
                        let gu = get_text(ui.edt_gu as HWND).trim().to_string();
                        let mut mods = Vec::new();
                        if is_checked(ui.chk_est as HWND) {
                            mods.push("mhol-estrellian".to_string());
                        }
                        if is_checked(ui.chk_bee as HWND) {
                            mods.push("mhol-beetles".to_string());
                        }
                        if is_checked(ui.chk_aoi as HWND) {
                            mods.push("mhol-aoi-hermitaur".to_string());
                        }
                        let lang = if ui.lang_zh { Lang::Zh } else { Lang::En };
                        let mode = if is_checked(ui.rad_mode_cn as HWND) {
                            InstallMode::CnEcosystem
                        } else {
                            InstallMode::EnStandalone
                        };
                        let quality = if is_checked(ui.rad_lite as HWND) {
                            TextureQuality::Lite
                        } else {
                            TextureQuality::Hd
                        };
                        let force_rebuild_assets = is_checked(ui.chk_force as HWND);
                        let res = if ol.is_empty() || gu.is_empty() {
                            Err(if ui.lang_zh {
                                "请先填写合法 MHOL 客户端目录与 MHGU 目标目录！".to_string()
                            } else {
                                "Please select both your MHOL client folder and MHGU target folder."
                                    .to_string()
                            })
                        } else {
                            inspect_target(&PathBuf::from(&gu)).map(|target| InstallPlan {
                                lang,
                                mode,
                                quality,
                                recipes_dir: ui.recipes_dir.clone(),
                                ol_client_dir: PathBuf::from(&ol),
                                target,
                                selected_modules: mods,
                                allow_encrypted_pak_metadata_only: false,
                                force_rebuild_assets,
                                asset_converter: None,
                                local_asset_cache: None,
                            })
                        };
                        (res, ui.edt_log as HWND, ui.lang_zh)
                    };

                    set_text(log_hwnd, "");
                    match plan_res.and_then(|p| {
                        execute_install_with_log(&p, &mut |line| append_log(log_hwnd, &line))
                    }) {
                        Ok(()) => {
                            let t = wide(if zh {
                                "MHOL-pansion v1.3 安装成功！"
                            } else {
                                "MHOL-pansion v1.3 installed successfully!"
                            });
                            let c = wide("MHOL-pansion v1.3");
                            unsafe { MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), 0x40) };
                        }
                        Err(e) => {
                            append_log(log_hwnd, &format!("[ERROR] {e}"));
                            let t = wide(&e);
                            let c = wide(if zh { "安装未完成" } else { "Installation Error" });
                            unsafe { MessageBoxW(hwnd, t.as_ptr(), c.as_ptr(), 0x10) };
                        }
                    }
                }
                _ => {}
            }
            0
        }
        WM_DESTROY => {
            unsafe { PostQuitMessage(0) };
            0
        }
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

pub fn launch_gui(recipes_dir: PathBuf) -> Result<(), String> {
    unsafe {
        CoInitialize(null_mut());
        let hinst = GetModuleHandleW(null());
        let cls = wide("MHOLPansionInstallerWnd");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: wnd_proc,
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: hinst,
            hIcon: null_mut(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW as *const u16),
            hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
            lpszMenuName: null(),
            lpszClassName: cls.as_ptr(),
        };
        RegisterClassW(&wc);

        let title = wide("MHOL-pansion v1.3 One-Click Installer");
        let hwnd = CreateWindowExW(
            0,
            cls.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_CLIPCHILDREN,
            140,
            90,
            728,
            620,
            null_mut(),
            null_mut(),
            hinst,
            null_mut(),
        );
        if hwnd.is_null() {
            return Err("Failed to create Win32 GUI window".into());
        }

        let font_name = wide("Segoe UI");
        let hfont = CreateFontW(-15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, font_name.as_ptr());

        let mk = |cls_n: &str,
                  txt: &str,
                  style: DWORD,
                  ex: DWORD,
                  x: i32,
                  y: i32,
                  w: i32,
                  h: i32,
                  id: usize|
         -> HWND {
            let cw = wide(cls_n);
            let tw = wide(txt);
            let ctrl = CreateWindowExW(
                ex,
                cw.as_ptr(),
                tw.as_ptr(),
                WS_CHILD | WS_VISIBLE | style,
                x,
                y,
                w,
                h,
                hwnd,
                id as HMENU,
                hinst,
                null_mut(),
            );
            SendMessageW(ctrl, WM_SETFONT, hfont as WPARAM, 1);
            ctrl
        };

        let lbl_title = mk("STATIC", "", 0, 0, 18, 14, 520, 24, 0);
        let btn_en = mk("BUTTON", "English", BS_PUSHBUTTON | WS_TABSTOP, 0, 548, 10, 74, 26, ID_LANG_EN);
        let btn_zh = mk("BUTTON", "简体中文", BS_PUSHBUTTON | WS_TABSTOP, 0, 626, 10, 74, 26, ID_LANG_ZH);
        let _ = (btn_en, btn_zh);

        let lbl_mode = mk("STATIC", "", 0, 0, 18, 48, 120, 22, 0);
        let rad_mode_en = mk("BUTTON", "", BS_AUTORADIOBUTTON | WS_GROUP | WS_TABSTOP, 0, 18, 70, 668, 22, ID_MODE_EN);
        let rad_mode_cn = mk("BUTTON", "", BS_AUTORADIOBUTTON | WS_TABSTOP, 0, 18, 94, 668, 22, ID_MODE_CN);
        SendMessageW(rad_mode_en, BM_SETCHECK, BST_CHECKED, 0);

        let lbl_ol = mk("STATIC", "", 0, 0, 18, 126, 668, 20, 0);
        let edt_ol = mk("EDIT", "", WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 18, 148, 586, 26, 0);
        let btn_ol = mk("BUTTON", "Browse...", BS_PUSHBUTTON | WS_TABSTOP, 0, 612, 148, 88, 26, ID_BROWSE_OL);

        let lbl_gu = mk("STATIC", "", 0, 0, 18, 184, 668, 20, 0);
        let default_gu = auto_discover_candidates()
            .first()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let edt_gu = mk("EDIT", &default_gu, WS_BORDER | ES_AUTOHSCROLL | WS_TABSTOP, WS_EX_CLIENTEDGE, 18, 206, 586, 26, 0);
        let btn_gu = mk("BUTTON", "Browse...", BS_PUSHBUTTON | WS_TABSTOP, 0, 612, 206, 88, 26, ID_BROWSE_GU);
        let lbl_status = mk("STATIC", "", 0, 0, 18, 236, 682, 20, 0);

        let lbl_mods = mk("STATIC", "", 0, 0, 18, 264, 300, 20, 0);
        let chk_est = mk("BUTTON", "", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 18, 286, 668, 22, ID_CHK_EST);
        let chk_bee = mk("BUTTON", "", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 18, 310, 668, 22, ID_CHK_BEE);
        let chk_aoi = mk("BUTTON", "", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 18, 334, 668, 22, ID_CHK_AOI);
        SendMessageW(chk_est, BM_SETCHECK, BST_CHECKED, 0);
        SendMessageW(chk_bee, BM_SETCHECK, BST_CHECKED, 0);
        SendMessageW(chk_aoi, BM_SETCHECK, BST_CHECKED, 0);

        let lbl_qual = mk("STATIC", "", 0, 0, 18, 368, 120, 22, 0);
        let rad_hd = mk("BUTTON", "", BS_AUTORADIOBUTTON | WS_GROUP | WS_TABSTOP, 0, 140, 366, 155, 22, ID_QUAL_HD);
        let rad_lite = mk("BUTTON", "", BS_AUTORADIOBUTTON | WS_TABSTOP, 0, 300, 366, 195, 22, ID_QUAL_LITE);
        let chk_force = mk("BUTTON", "", BS_AUTOCHECKBOX | WS_TABSTOP, 0, 502, 366, 200, 22, ID_CHK_FORCE);
        SendMessageW(rad_hd, BM_SETCHECK, BST_CHECKED, 0);
        SendMessageW(rad_lite, BM_SETCHECK, BST_UNCHECKED, 0);
        SendMessageW(chk_force, BM_SETCHECK, BST_UNCHECKED, 0);

        let btn_install = mk("BUTTON", "", BS_DEFPUSHBUTTON | WS_TABSTOP, 0, 18, 400, 682, 36, ID_INSTALL);
        let edt_log = mk("EDIT", "", WS_BORDER | WS_VSCROLL | ES_MULTILINE | ES_READONLY, WS_EX_CLIENTEDGE, 18, 446, 682, 122, 0);

        let handles = UiHandles {
            hwnd: hwnd as usize,
            lbl_title: lbl_title as usize,
            lbl_mode: lbl_mode as usize,
            rad_mode_en: rad_mode_en as usize,
            rad_mode_cn: rad_mode_cn as usize,
            lbl_ol: lbl_ol as usize,
            edt_ol: edt_ol as usize,
            btn_ol: btn_ol as usize,
            lbl_gu: lbl_gu as usize,
            edt_gu: edt_gu as usize,
            btn_gu: btn_gu as usize,
            lbl_status: lbl_status as usize,
            lbl_mods: lbl_mods as usize,
            chk_est: chk_est as usize,
            chk_bee: chk_bee as usize,
            chk_aoi: chk_aoi as usize,
            lbl_qual: lbl_qual as usize,
            rad_hd: rad_hd as usize,
            rad_lite: rad_lite as usize,
            chk_force: chk_force as usize,
            btn_install: btn_install as usize,
            edt_log: edt_log as usize,
            lang_zh: false,
            recipes_dir,
        };
        apply_language(&handles);
        append_log(
            edt_log,
            "Ready (v1.3). Select your retail MHOL 2.0 client (.ifs / unpacked) and MHGU folder, then click Install.",
        );
        *UI.lock().unwrap() = Some(handles);

        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        let mut m = std::mem::zeroed::<MSG>();
        while GetMessageW(&mut m, null_mut(), 0, 0) > 0 {
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}
