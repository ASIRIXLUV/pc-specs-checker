#include "specs.hpp"
#include <windows.h>
#include <windowsx.h>
#include <dwmapi.h>
#include <algorithm>
#include <array>
#include <cstring>
#include <thread>

namespace {
constexpr UINT scanDone = WM_APP + 1;
constexpr int refreshId = 101, copyId = 102;
constexpr COLORREF black = RGB(0,0,0), white = RGB(255,255,255);
HBRUSH brush(bool light) { return static_cast<HBRUSH>(GetStockObject(light ? WHITE_BRUSH : BLACK_BRUSH)); }

struct App {
    HWND window{}, list{}, refresh{}, copy{};
    UINT dpi = 96;
    HFONT brand{}, title{}, mono{}, label{}, value{}, detail{}, action{};
    Snapshot snapshot, next;
    std::thread worker;
    bool busy = false;
    int offset = 0, wheelRemainder = 0;
    std::wstring notice;
    int px(int dip) const { return MulDiv(dip, dpi, 96); }
    void fonts() {
        for (auto f : {brand,title,mono,label,value,detail,action}) if (f) DeleteObject(f);
        auto font = [&](int size, int weight, const wchar_t* name) {
            return CreateFontW(-px(size),0,0,0,weight,FALSE,FALSE,FALSE,DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,CLIP_DEFAULT_PRECIS,ANTIALIASED_QUALITY,DEFAULT_PITCH,name);
        };
        brand = font(14,FW_SEMIBOLD,L"Segoe UI");
        title = font(38,FW_BOLD,L"Segoe UI");
        mono = font(14,FW_NORMAL,L"Consolas");
        label = font(15,FW_NORMAL,L"Segoe UI");
        value = font(19,FW_SEMIBOLD,L"Segoe UI");
        detail = font(14,FW_NORMAL,L"Segoe UI");
        action = font(15,FW_SEMIBOLD,L"Segoe UI");
    }
};

App& state(HWND w) { return *reinterpret_cast<App*>(GetWindowLongPtrW(w,GWLP_USERDATA)); }
void rect(HDC dc, int x, int y, int width, int height, bool light) {
    RECT r{x,y,x+width,y+height};
    FillRect(dc,&r,brush(light));
}
int drawText(HDC dc, HFONT font, const std::wstring& text, RECT box, UINT flags) {
    auto prev = SelectObject(dc,font);
    auto h = DrawTextW(dc,text.c_str(),static_cast<int>(text.size()),&box,flags | DT_NOPREFIX);
    SelectObject(dc,prev);
    return h;
}

void mark(HDC dc, const App& a, int x, int y) {
    // Chip silhouette and four pairs of pins, aligned to the same grid.
    auto block = [&](int dx,int dy,int w,int h,bool light) {
        rect(dc,x+a.px(dx),y+a.px(dy),a.px(w),a.px(h),light);
    };
    block(3,3,14,14,true);
    block(5,5,10,10,false);
    block(8,8,4,4,true);
    for (int p : {6,12}) {
        block(p,0,2,3,true); block(p,17,2,3,true);
        block(0,p,3,2,true); block(17,p,3,2,true);
    }
}

int rows(App& a, HDC dc, int width, bool paint) {
    const int left = a.px(32), right = width-left;
    const int split = left + std::clamp(width/3, a.px(152), a.px(232));
    int y = -a.offset;
    SetBkMode(dc,TRANSPARENT);
    SetTextColor(dc,black);
    for (const auto& row : a.snapshot.rows) {
        const UINT wrap = DT_WORDBREAK | DT_EDITCONTROL;
        auto measured = [&](HFONT f, const std::wstring& str, int x1, int x2) {
            return drawText(dc,f,str,{x1,0,x2,0},wrap|DT_CALCRECT);
        };
        int vh = measured(a.value,row.value,split,right);
        int dh = row.detail.empty() ? 0 : measured(a.detail,row.detail,split,right);
        int lh = measured(a.label,row.label,left,split-a.px(16));
        int height = std::max(a.px(64), a.px(24)+std::max(lh,vh+(dh ? dh+a.px(3) : 0)));
        if (paint) {
            if (y+a.offset > 0) rect(dc,left,y,right-left,1,false);
            int top = y + (height - vh - (dh ? dh+a.px(3) : 0))/2;
            drawText(dc,a.label,row.label,{left,top+a.px(2),split-a.px(16),y+height},wrap);
            drawText(dc,a.value,row.value,{split,top,right,top+vh},wrap);
            if (dh) drawText(dc,a.detail,row.detail,{split,top+vh+a.px(3),right,y+height},wrap);
        }
        y += height;
    }
    return y+a.offset;
}
void updateScroll(App& a) {
    RECT r{};
    GetClientRect(a.list,&r);
    HDC dc = GetDC(a.list);
    // Measure using the full width first, to remove the scrollbar when content fits again.
    int full = r.right + ((GetWindowLongPtrW(a.list,GWL_STYLE)&WS_VSCROLL) ?
        GetSystemMetricsForDpi(SM_CXVSCROLL,a.dpi) : 0);
    int h = rows(a,dc,full,false);
    if (h > r.bottom) h = rows(a,dc,full-GetSystemMetricsForDpi(SM_CXVSCROLL,a.dpi),false);
    ReleaseDC(a.list,dc);
    a.offset = std::clamp(a.offset,0,std::max(0,h-static_cast<int>(r.bottom)));
    SCROLLINFO si{sizeof(si),SIF_RANGE|SIF_PAGE|SIF_POS,0,std::max(0,h-1),
        static_cast<UINT>(std::max(1L,r.bottom)),a.offset,0};
    SetScrollInfo(a.list,SB_VERT,&si,TRUE);
    InvalidateRect(a.list,nullptr,FALSE);
}
void scroll(App& a, int pos) {
    SCROLLINFO si{sizeof(si),SIF_ALL};
    GetScrollInfo(a.list,SB_VERT,&si);
    a.offset = std::clamp(pos,0,std::max(0,si.nMax-static_cast<int>(si.nPage)+1));
    SetScrollPos(a.list,SB_VERT,a.offset,TRUE);
    InvalidateRect(a.list,nullptr,FALSE);
}

LRESULT CALLBACK listProc(HWND w, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg==WM_NCCREATE) {
        auto cs = reinterpret_cast<CREATESTRUCTW*>(lp);
        SetWindowLongPtrW(w,GWLP_USERDATA,reinterpret_cast<LONG_PTR>(cs->lpCreateParams));
    }
    if (!GetWindowLongPtrW(w,GWLP_USERDATA)) return DefWindowProcW(w,msg,wp,lp);
    auto& a = state(w);
    switch (msg) {
    case WM_ERASEBKGND: return 1;
    case WM_PAINT: {
        PAINTSTRUCT ps{};
        HDC dc = BeginPaint(w,&ps);
        FillRect(dc,&ps.rcPaint,brush(true));
        RECT r{}; GetClientRect(w,&r);
        if (a.snapshot.rows.empty()) {
            SetBkMode(dc,TRANSPARENT);
            drawText(dc,a.label,L"Чтение характеристик…",r,DT_CENTER|DT_VCENTER|DT_SINGLELINE);
        } else rows(a,dc,r.right,true);
        EndPaint(w,&ps);
        return 0;
    }
    case WM_MOUSEWHEEL: {
        a.wheelRemainder += GET_WHEEL_DELTA_WPARAM(wp);
        int steps = a.wheelRemainder / WHEEL_DELTA;
        a.wheelRemainder %= WHEEL_DELTA;
        UINT lines = 3;
        SystemParametersInfoW(SPI_GETWHEELSCROLLLINES,0,&lines,0);
        RECT r{}; GetClientRect(w,&r);
        scroll(a,a.offset - steps * (lines == WHEEL_PAGESCROLL ? int(r.bottom) : a.px(20)*int(std::min(lines,100u))));
        return 0;
    }
    case WM_VSCROLL: {
        SCROLLINFO si{sizeof(si),SIF_ALL};
        GetScrollInfo(w,SB_VERT,&si);
        int pos = a.offset;
        switch (LOWORD(wp)) {
        case SB_LINEUP: pos-=a.px(24); break;
        case SB_LINEDOWN: pos+=a.px(24); break;
        case SB_PAGEUP: pos-=static_cast<int>(si.nPage); break;
        case SB_PAGEDOWN: pos+=static_cast<int>(si.nPage); break;
        case SB_TOP: pos=0; break;
        case SB_BOTTOM: pos=si.nMax; break;
        case SB_THUMBTRACK: case SB_THUMBPOSITION: pos=si.nTrackPos; break;
        default: return 0;
        }
        scroll(a,pos);
        return 0;
    }
    }
    return DefWindowProcW(w,msg,wp,lp);
}

void layout(App& a) {
    RECT r{}; GetClientRect(a.window,&r);
    int pad = a.px(32), header = a.px(122), footer = a.px(72);
    MoveWindow(a.refresh,r.right-pad-a.px(114),a.px(22),a.px(114),a.px(34),TRUE);
    MoveWindow(a.copy,r.right-pad-a.px(174),r.bottom-a.px(54),a.px(174),a.px(36),TRUE);
    MoveWindow(a.list,0,header,r.right,std::max(1,int(r.bottom)-header-footer),TRUE);
    updateScroll(a);
    InvalidateRect(a.window,nullptr,TRUE);
}

void scan(App& a) {
    if (a.busy) return;
    if (GetFocus()==a.refresh) SetFocus(a.window);
    a.busy = true;
    a.notice = L"Чтение характеристик…";
    EnableWindow(a.refresh,FALSE);
    InvalidateRect(a.window,nullptr,FALSE);
    a.worker = std::thread([&a] {
        a.next = inspectComputer();
        PostMessageW(a.window,scanDone,0,0);
    });
}

bool copyReport(HWND owner, const Snapshot& s) {
    auto report = formatReport(s);
    auto bytes = (report.size()+1)*sizeof(wchar_t);
    auto memory = GlobalAlloc(GMEM_MOVEABLE,bytes);
    if (!memory) return false;
    auto ptr = GlobalLock(memory);
    if (!ptr) { GlobalFree(memory); return false; }
    std::memcpy(ptr,report.c_str(),bytes);
    GlobalUnlock(memory);
    bool ok = false;
    if (OpenClipboard(owner)) {
        ok = EmptyClipboard() && SetClipboardData(CF_UNICODETEXT,memory);
        CloseClipboard();
    }
    if (!ok) GlobalFree(memory);
    return ok;
}

LRESULT CALLBACK windowProc(HWND w, UINT msg, WPARAM wp, LPARAM lp) {
    if (msg==WM_NCCREATE) {
        auto cs = reinterpret_cast<CREATESTRUCTW*>(lp);
        SetWindowLongPtrW(w,GWLP_USERDATA,reinterpret_cast<LONG_PTR>(cs->lpCreateParams));
    }
    if (!GetWindowLongPtrW(w,GWLP_USERDATA)) return DefWindowProcW(w,msg,wp,lp);
    App& a = state(w);
    switch (msg) {
    case WM_CREATE: {
        a.window=w; a.dpi=GetDpiForWindow(w); a.fonts();
        auto instance = reinterpret_cast<CREATESTRUCTW*>(lp)->hInstance;
        auto button = [&](int id,const wchar_t* name) {
            return CreateWindowExW(0,L"BUTTON",name,WS_CHILD|WS_VISIBLE|WS_TABSTOP|BS_OWNERDRAW,
                0,0,0,0,w,reinterpret_cast<HMENU>(static_cast<INT_PTR>(id)),instance,nullptr);
        };
        a.refresh=button(refreshId,L"Обновить"); a.copy=button(copyId,L"Копировать отчёт");
        a.list=CreateWindowExW(0,L"SpecRows",nullptr,WS_CHILD|WS_VISIBLE|WS_VSCROLL,
            0,0,0,0,w,nullptr,instance,&a);
        if (!a.copy || !a.refresh || !a.list) return -1;
        EnableWindow(a.copy,FALSE);
        COLORREF bg=black, fg=white;
        DwmSetWindowAttribute(w,35,&bg,sizeof(bg));
        DwmSetWindowAttribute(w,36,&fg,sizeof(fg));
        layout(a); scan(a);
        return 0;
    }
    case scanDone:
        a.worker.join();
        a.snapshot=std::move(a.next); a.busy=false; a.notice.clear();
        EnableWindow(a.refresh,TRUE); EnableWindow(a.copy,TRUE);
        updateScroll(a); InvalidateRect(w,nullptr,TRUE); return 0;
    case WM_COMMAND:
        if (LOWORD(wp)==refreshId) scan(a);
        if (LOWORD(wp)==copyId && !a.snapshot.rows.empty()) {
            a.notice = copyReport(w,a.snapshot) ? L"Отчёт скопирован" : L"Буфер обмена занят";
            SetTimer(w,1,2400,nullptr); InvalidateRect(w,nullptr,FALSE);
        }
        return 0;
    case WM_TIMER:
        KillTimer(w,1); if (!a.busy) a.notice.clear();
        InvalidateRect(w,nullptr,FALSE); return 0;
    case WM_MOUSEWHEEL: return SendMessageW(a.list,msg,wp,lp);
    case WM_SIZE: if (a.list && wp!=SIZE_MINIMIZED) layout(a); return 0;
    case WM_GETMINMAXINFO: {
        auto m=reinterpret_cast<MINMAXINFO*>(lp);
        m->ptMinTrackSize={a.px(530),a.px(390)};
        return 0;
    }
    case WM_DPICHANGED: {
        a.dpi=HIWORD(wp); a.fonts();
        const RECT r=*reinterpret_cast<RECT*>(lp);
        SetWindowPos(w,nullptr,r.left,r.top,r.right-r.left,r.bottom-r.top,SWP_NOZORDER|SWP_NOACTIVATE);
        layout(a); return 0;
    }
    case WM_ERASEBKGND: return 1;
    case WM_PAINT: {
        PAINTSTRUCT ps{}; HDC dc=BeginPaint(w,&ps);
        RECT r{}; GetClientRect(w,&r);
        int pad=a.px(32), foot=r.bottom-a.px(72);
        FillRect(dc,&ps.rcPaint,brush(true)); rect(dc,0,0,r.right,a.px(122),false);
        SetBkMode(dc,TRANSPARENT); SetTextColor(dc,white);
        mark(dc,a,pad,a.px(26));
        drawText(dc,a.brand,L"PC Specs Checker",{pad+a.px(30),a.px(22),r.right/2,a.px(50)},DT_VCENTER|DT_SINGLELINE);
        drawText(dc,a.title,L"Конфигурация",{pad,a.px(55),r.right-pad,a.px(112)},DT_VCENTER|DT_SINGLELINE);
        rect(dc,0,foot,r.right,1,false); SetTextColor(dc,black);
        int textEnd=r.right-pad-a.px(192);
        drawText(dc,a.mono,a.snapshot.computer,{pad,foot+a.px(13),textEnd,r.bottom},DT_SINGLELINE|DT_END_ELLIPSIS);
        auto status=a.notice.empty() ? L"Обновлено в " + a.snapshot.time : a.notice;
        drawText(dc,a.detail,status,{pad,foot+a.px(34),textEnd,r.bottom},DT_SINGLELINE|DT_END_ELLIPSIS);
        EndPaint(w,&ps); return 0;
    }
    case WM_DRAWITEM: {
        auto d=reinterpret_cast<DRAWITEMSTRUCT*>(lp);
        bool pressed=(d->itemState&ODS_SELECTED)!=0;
        bool light=pressed;
        RECT r=d->rcItem;
        FillRect(d->hDC,&r,brush(light));
        FrameRect(d->hDC,&r,brush(d->CtlID==refreshId));
        SetBkMode(d->hDC,TRANSPARENT); SetTextColor(d->hDC,light ? black : white);
        const wchar_t* caption=d->CtlID==refreshId ? (a.busy ? L"Чтение…" : L"Обновить") : L"Копировать отчёт";
        drawText(d->hDC,a.action,caption,r,DT_CENTER|DT_VCENTER|DT_SINGLELINE);
        if ((d->itemState&ODS_FOCUS) && !(d->itemState&ODS_NOFOCUSRECT)) {
            InflateRect(&r,-a.px(4),-a.px(4)); FrameRect(d->hDC,&r,brush(!light));
        }
        return TRUE;
    }
    case WM_DESTROY: PostQuitMessage(0); return 0;
    }
    return DefWindowProcW(w,msg,wp,lp);
}
}

int WINAPI wWinMain(HINSTANCE instance,HINSTANCE,PWSTR,int show) {
    SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    App a;
    WNDCLASSW cls{};
    cls.hInstance=instance; cls.hCursor=LoadCursorW(nullptr,IDC_ARROW);
    cls.lpfnWndProc=listProc; cls.lpszClassName=L"SpecRows";
    if (!RegisterClassW(&cls)) return 1;
    cls.lpszClassName=L"PCSpecsChecker"; cls.lpfnWndProc=windowProc;
    if (!RegisterClassW(&cls)) return 1;
    a.dpi=GetDpiForSystem();
    RECT work{}; SystemParametersInfoW(SPI_GETWORKAREA,0,&work,0);
    int width=std::min(a.px(784),int(work.right-work.left));
    int height=std::min(a.px(713),int(work.bottom-work.top));
    auto w=CreateWindowExW(0,cls.lpszClassName,L"PC Specs Checker",WS_OVERLAPPEDWINDOW|WS_CLIPCHILDREN,
        work.left+(work.right-work.left-width)/2,work.top+(work.bottom-work.top-height)/2,
        width,height,nullptr,nullptr,instance,&a);
    if (!w) return 1;
    ShowWindow(w,show);
    MSG msg{};
    while (GetMessageW(&msg,nullptr,0,0)>0) {
        if (msg.message==WM_KEYDOWN) {
            if (msg.wParam==VK_F5) { scan(a); continue; }
            if (msg.wParam=='C' && GetKeyState(VK_CONTROL)<0) { SendMessageW(w,WM_COMMAND,copyId,0); continue; }
            int code=-1;
            switch (msg.wParam) {
            case VK_UP: code=SB_LINEUP; break; case VK_DOWN: code=SB_LINEDOWN; break;
            case VK_PRIOR: code=SB_PAGEUP; break; case VK_NEXT: code=SB_PAGEDOWN; break;
            case VK_HOME: code=SB_TOP; break; case VK_END: code=SB_BOTTOM; break;
            }
            if (code>=0) { SendMessageW(a.list,WM_VSCROLL,code,0); continue; }
            if (msg.wParam==VK_RETURN && (GetFocus()==a.copy || GetFocus()==a.refresh)) {
                SendMessageW(GetFocus(),BM_CLICK,0,0); continue;
            }
        }
        if (!IsDialogMessageW(w,&msg)) { TranslateMessage(&msg); DispatchMessageW(&msg); }
    }
    if (a.worker.joinable()) a.worker.join();
    for (auto f : {a.brand,a.title,a.mono,a.label,a.value,a.detail,a.action}) if (f) DeleteObject(f);
    return 0;
}
