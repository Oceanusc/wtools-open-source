use std::{ffi::OsString, mem::{size_of, ManuallyDrop}, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    core::{w, Error, Interface, PCSTR, PCWSTR, PSTR, PWSTR, HRESULT},
    Win32::{
        Foundation::{E_NOTIMPL, ERROR_CANCELLED, HWND, PROPERTYKEY, RPC_E_CHANGED_MODE},
        System::{
            Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IBindCtx, IServiceProvider, CLSCTX_ALL, COINIT_APARTMENTTHREADED},
            Variant::{VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_I4},
        },
        UI::{
            Shell::{Common::ITEMIDLIST, PropertiesSystem::PSGetPropertyKeyFromName, *},
            WindowsAndMessaging::{CreatePopupMenu, DestroyMenu, GetAncestor, IsWindowVisible, GA_ROOT, SW_SHOWNORMAL},
        },
    },
};
use std::{ffi::OsStr, os::windows::{ffi::OsStrExt, io::{AsRawHandle, FromRawHandle, OwnedHandle}}};
use windows_sys::Win32::{
    Foundation::WAIT_OBJECT_0,
    System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE},
};

const APPS_FOLDER: &str = "shell:AppsFolder\\";
pub const SETTINGS_TARGET: &str = "shell:AppsFolder\\windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel";

pub fn is_app_target(target: &str) -> bool {
    target.starts_with(APPS_FOLDER)
}

struct Apartment(bool);

impl Apartment {
    fn enter() -> windows::core::Result<Self> {
        let status = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if status == RPC_E_CHANGED_MODE {
            return Ok(Self(false));
        }
        status.ok()?;
        Ok(Self(true))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn take_string(value: PWSTR) -> Option<String> {
    if value.is_null() {
        return None;
    }
    unsafe {
        let result = value.to_string().ok().filter(|s| !s.is_empty());
        CoTaskMemFree(Some(value.0.cast()));
        result
    }
}

pub fn explorer_directory(handle: usize) -> Option<PathBuf> {
    let _apartment = Apartment::enter().ok()?;
    let root = HWND(handle as _);
    let windows: IShellWindows = unsafe { CoCreateInstance(&ShellWindows, None, CLSCTX_ALL) }.ok()?;
    let count = unsafe { windows.Count() }.ok()?;

    // ShellWindows can contain several tabs for the same Explorer window.
    let mut active_view = None;
    for index in 0..count {
        let item = VARIANT { Anonymous: VARIANT_0 { Anonymous: ManuallyDrop::new(VARIANT_0_0 {
            vt: VT_I4, Anonymous: VARIANT_0_0_0 { lVal: index }, ..Default::default()
        }) } };
        let view = unsafe {
            windows.Item(&item).and_then(|item| item.cast::<IServiceProvider>())
                .and_then(|service| service.QueryService::<IShellBrowser>(&SID_STopLevelBrowser))
                .and_then(|browser| browser.QueryActiveShellView())
                .and_then(|view| view.GetWindow().map(|hwnd| (view, hwnd)))
        };
        let Ok((view, hwnd)) = view else { continue };
        if !unsafe { IsWindowVisible(hwnd).as_bool() && GetAncestor(hwnd, GA_ROOT) == root } {
            continue;
        }
        if let Some((_, previous)) = &active_view {
            if *previous != hwnd {
                return None;
            }
        }
        active_view = Some((view, hwnd));
    }
    let (view, _) = active_view?;
    let folder = view.cast::<IFolderView>().ok()?;
    unsafe {
        let folder = folder.GetFolder::<IPersistFolder2>().ok()?;
        let id = folder.GetCurFolder().ok()?;
        if id.is_null() { return None; }
        let path = SHGetNameFromIDList(id, SIGDN_FILESYSPATH);
        CoTaskMemFree(Some(id.cast()));
        let path = path.ok()?;
        if path.is_null() { return None; }
        let value = PathBuf::from(OsString::from_wide(path.as_wide()));
        CoTaskMemFree(Some(path.0.cast()));
        value.is_absolute().then_some(value)
    }
}

pub struct AppInfo {
    pub name: String,
    pub id: Option<String>,
    pub link_target: Option<String>,
    pub arguments: String,
}

pub struct Catalog {
    _apartment: Apartment,
    app_id: PROPERTYKEY,
    link_target: PROPERTYKEY,
    arguments: PROPERTYKEY,
}

impl Catalog {
    pub fn new() -> Option<Self> {
        fn property(name: PCWSTR) -> Option<PROPERTYKEY> {
            let mut key = PROPERTYKEY::default();
            unsafe { PSGetPropertyKeyFromName(name, &mut key).ok()? };
            Some(key)
        }

        Some(Self {
            _apartment: Apartment::enter().ok()?,
            app_id: property(w!("System.AppUserModel.ID"))?,
            link_target: property(w!("System.Link.TargetParsingPath"))?,
            arguments: property(w!("System.Link.Arguments"))?,
        })
    }

    fn describe(&self, item: &IShellItem) -> Option<AppInfo> {
        let name = take_string(unsafe { item.GetDisplayName(SIGDN_NORMALDISPLAY) }.ok()?)?;
        let item = item.cast::<IShellItem2>().ok();
        let property = |key: &PROPERTYKEY| take_string(unsafe { item.as_ref()?.GetString(key) }.ok()?);
        Some(AppInfo {
            name,
            id: property(&self.app_id),
            link_target: property(&self.link_target),
            arguments: property(&self.arguments).unwrap_or_default(),
        })
    }

    pub fn describe_path(&self, path: &str) -> Option<AppInfo> {
        self.describe(&parse_item(path).ok()?)
    }

    pub fn apps(&self) -> Vec<(String, AppInfo)> {
        let enumerator = unsafe {
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
                .and_then(|folder| folder.BindToHandler::<_, IEnumShellItems>(None::<&IBindCtx>, &BHID_EnumItems))
        };
        let Ok(enumerator) = enumerator else { return Vec::new() };
        let mut apps = Vec::new();
        loop {
            let mut items = [None];
            let mut fetched = 0;
            if unsafe { enumerator.Next(&mut items, Some(&mut fetched)) }.is_err() || fetched == 0 {
                break;
            }
            let [Some(item)] = items else { break };
            let Some(info) = self.describe(&item) else { continue };
            let id = info.id.clone().or_else(|| {
                take_string(unsafe { item.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) }.ok()?)
            });
            if let Some(id) = id {
                apps.push((format!("{APPS_FOLDER}{id}"), info));
            }
        }
        apps
    }
}

fn parse_item(target: &str) -> windows::core::Result<IShellItem> {
    let target: Vec<u16> = target.encode_utf16().chain([0]).collect();
    unsafe { SHCreateItemFromParsingName(PCWSTR(target.as_ptr()), None::<&IBindCtx>) }
}

pub fn with_id_list<T>(target: &str, use_id: impl FnOnce(*mut ITEMIDLIST) -> T) -> windows::core::Result<T> {
    let _apartment = Apartment::enter()?;
    let item = parse_item(target)?;
    let id = unsafe { SHGetIDListFromObject(&item)? };
    let result = use_id(id);
    unsafe { CoTaskMemFree(Some(id.cast())) };
    Ok(result)
}

pub fn open(target: &str) -> Result<(), String> {
    with_id_list(target, |id| {
        let mut info = SHELLEXECUTEINFOW {
            cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_INVOKEIDLIST | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: w!("open"),
            lpIDList: id.cast(),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        unsafe { ShellExecuteExW(&mut info) }
    })
    .and_then(|result| result)
    .map_err(|error| format!("无法打开应用：{}", error.message()))
}

pub fn show_in_explorer(target: &str) -> Result<(), String> {
    with_id_list(target, |id| unsafe { SHOpenFolderAndSelectItems(id, None, 0) })
        .and_then(|result| result)
        .map_err(|error| format!("无法打开文件位置：{}", error.message()))
}

fn recycle_bin_is_empty() -> bool {
    let mut info = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as u32,
        ..Default::default()
    };
    (unsafe { SHQueryRecycleBinW(PCWSTR::null(), &mut info) }).is_ok() && info.i64NumItems == 0
}

pub fn empty_recycle_bin() -> Result<(), String> {
    let _apartment = Apartment::enter()
        .map_err(|error| format!("无法访问回收站：{}", error.message()))?;
    if recycle_bin_is_empty() {
        return Ok(());
    }
    let flags = SHERB_NOCONFIRMATION | SHERB_NOPROGRESSUI | SHERB_NOSOUND;
    match unsafe { SHEmptyRecycleBinW(None, PCWSTR::null(), flags) } {
        Ok(()) => Ok(()),
        Err(_) if recycle_bin_is_empty() => Ok(()),
        Err(error) => Err(format!("无法清空回收站：{}", error.message())),
    }
}

fn elevation_command(target: &str) -> windows::core::Result<Option<(IContextMenu, usize)>> {
    let item = parse_item(target)?;
    let context = unsafe { item.BindToHandler::<_, IContextMenu>(None::<&IBindCtx>, &BHID_SFUIObject)? };
    let menu = unsafe { CreatePopupMenu()? };
    let count = unsafe { context.QueryContextMenu(menu, 0, 1, 0x7fff, CMF_EXTENDEDVERBS) };
    let command = if count.is_ok() {
        (0..(count.0 as usize & 0xffff)).find(|&index| {
            let mut verb = [0u16; 32];
            let result = unsafe {
                context.GetCommandString(index, GCS_VERBW, None, PSTR(verb.as_mut_ptr().cast()), verb.len() as u32)
            };
            if result.is_ok() && String::from_utf16_lossy(&verb).trim_end_matches('\0').eq_ignore_ascii_case("runas") {
                return true;
            }
            let mut verb = [0u8; 32];
            let result = unsafe {
                context.GetCommandString(index, GCS_VERBA, None, PSTR(verb.as_mut_ptr()), verb.len() as u32)
            };
            result.is_ok() && verb.starts_with(b"runas\0")
        })
    } else {
        None
    };
    let _ = unsafe { DestroyMenu(menu) };
    Ok(command.map(|index| (context, index)))
}

pub fn can_elevate(target: &str) -> bool {
    let Ok(_apartment) = Apartment::enter() else { return false };
    elevation_command(target).is_ok_and(|command| command.is_some())
}

pub fn run_elevated(target: &str, parameters: Option<&str>) -> Result<(), String> {
    let outcome = (|| -> windows::core::Result<()> {
        let _apartment = Apartment::enter()?;
        if is_app_target(target) {
            let (context, index) = elevation_command(target)?
                .ok_or_else(|| Error::from_hresult(E_NOTIMPL))?;
            let command = CMINVOKECOMMANDINFO {
                cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                lpVerb: PCSTR(index as *const u8),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            return unsafe { context.InvokeCommand(&command) };
        }

        launch_elevated_file(OsStr::new(target), parameters, false).map(|_| ())
    })();
    outcome.map_err(elevation_error)
}

fn launch_elevated_file(target: &OsStr, parameters: Option<&str>, wait: bool) -> windows::core::Result<Option<OwnedHandle>> {
    let target: Vec<u16> = target.encode_wide().chain([0]).collect();
    let parameters = parameters.map(|s| s.encode_utf16().chain([0]).collect::<Vec<_>>());
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI | if wait { SEE_MASK_NOCLOSEPROCESS } else { 0 },
        lpVerb: w!("runas"),
        lpFile: PCWSTR(target.as_ptr()),
        lpParameters: parameters.as_ref().map_or(PCWSTR::null(), |s| PCWSTR(s.as_ptr())),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut info)?;
        Ok((!info.hProcess.is_invalid()).then(|| OwnedHandle::from_raw_handle(info.hProcess.0)))
    }
}

fn elevation_error(error: Error) -> String {
    if error.code() == HRESULT::from_win32(ERROR_CANCELLED.0) {
        "已取消管理员权限请求".into()
    } else {
        format!("无法以管理员身份运行：{}", error.message())
    }
}

pub fn run_elevated_and_wait(target: &OsStr, parameters: &str) -> Result<u32, String> {
    let _apartment = Apartment::enter().map_err(elevation_error)?;
    let child = launch_elevated_file(target, Some(parameters), true)
        .map_err(elevation_error)?
        .ok_or("无法取得管理员进程句柄")?;
    let handle = child.as_raw_handle();
    let mut code = 0;
    if unsafe { WaitForSingleObject(handle, INFINITE) } != WAIT_OBJECT_0
        || unsafe { GetExitCodeProcess(handle, &mut code) } == 0
    {
        return Err(format!("无法读取管理员进程结果：{}", std::io::Error::last_os_error()));
    }
    Ok(code)
}
