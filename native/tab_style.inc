// The native bar belongs to AppKit. Keep a weak reference to the actual
// right-clicked tab and discard a command if the group changed meanwhile.
static char wbTabStyleKey;
static NSArray<NSColor *> *wbTabColors(void){
    return @[NSColor.clearColor,NSColor.systemBlueColor,NSColor.systemPurpleColor,
        NSColor.systemPinkColor,NSColor.systemRedColor,NSColor.systemOrangeColor,
        NSColor.systemYellowColor,NSColor.systemGreenColor,NSColor.systemMintColor,NSColor.systemGrayColor];
}
@interface WBTabStyle:NSObject<NSMenuItemValidation>
@property(nonatomic,weak) NSWindow *owner;
@property(nonatomic,strong) NSTextField *label;
@property(nonatomic,strong) NSFont *sourceFont;
@property(nonatomic) BOOL fontReady;
@property(nonatomic,strong) NSView *dot;
@property(nonatomic,strong) NSButton *reset,*standaloneReset;
@property(nonatomic,strong) NSTitlebarAccessoryViewController *zoomAccessory;
@property(nonatomic) BOOL showAccessory,templateLoaded;
@property(nonatomic) NSInteger pending,color,requested;
@property(nonatomic,copy) NSArray<NSNumber *> *pendingOrder;
@property(nonatomic,copy) NSArray<NSNumber *> *snapshot;
@property(nonatomic,copy) NSString *editedTitle;
- (void)rename;
@end
static WBTabStyle *wbTabStyle(NSWindow *w){return objc_getAssociatedObject(w,&wbTabStyleKey);}
static NSArray *wbTabOrder(NSWindow *w){return [w.tabbedWindows valueForKey:@"windowNumber"]?:@[];}
#include "tab_editor.inc"
@implementation WBTabStyle
- (BOOL)validateMenuItem:(NSMenuItem *)item {
    if(item.action!=@selector(choose:))return YES;
    NSWindow *owner=self.owner;
    NSWindow *selected=owner.tabGroup.selectedWindow;
    if(!owner || !selected || selected.attachedSheet || ![self.snapshot isEqual:wbTabOrder(owner)])return NO;
    // This is the right-clicked tab, which can differ from the selected tab.
    if(item.tag==3)return owner.tabbedWindows.lastObject!=owner;
    if(item.tag==2)return owner.tabbedWindows.count>1;
    return YES;
}
- (void)rename {
    NSArray *order=_snapshot;
    dispatch_async(dispatch_get_main_queue(),^{
        if(![order isEqual:wbTabOrder(self.owner)] || self.owner.tabGroup.selectedWindow.attachedSheet)return;
        if(!wbBeginInlineTab(self)){
            WBTabStyle *receiver=wbTabStyle(self.owner.tabGroup.selectedWindow);
            receiver.pendingOrder=order;
            receiver.requested=[order indexOfObject:@(self.owner.windowNumber)]+1;
            receiver.pending=4;
            wbWakeWindow(receiver.owner);
        }
    });
}
- (void)pick:(NSButton *)sender {
    if(![_snapshot isEqual:wbTabOrder(_owner)])return;
    _pendingOrder=_snapshot;
    _pending=10+sender.tag;
    wbWakeWindow(_owner);
    [sender.enclosingMenuItem.menu cancelTracking];
}
- (void)choose:(NSMenuItem *)sender {
    if(![self validateMenuItem:sender])return;
    if(sender.tag==4){[self rename];return;}
    NSWindow *selected=_owner.tabGroup.selectedWindow;
    WBTabStyle *receiver=wbTabStyle(selected);
    if(!receiver || selected.attachedSheet)return;
    receiver.pendingOrder=_snapshot;
    receiver.requested=[_snapshot indexOfObject:@(_owner.windowNumber)]+1;
    receiver.pending=sender.tag;
    wbWakeWindow(receiver.owner);
}
- (void)unzoom:(id)sender {
    _pendingOrder=wbTabOrder(_owner);
    _pending=5;
    wbWakeWindow(_owner);
}
@end
static NSView *wbSwatches(WBTabStyle *style){
    CGFloat left=NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=26?40:12;
    NSView *box=[[NSView alloc]initWithFrame:NSMakeRect(0,0,left+120,72)];
    NSTextField *label=[NSTextField labelWithString:wb_english()?@"Tab Color":@"标签页颜色"];
    [label sizeToFit];
    [label setFrameOrigin:NSMakePoint(left,51)];
    [box addSubview:label];
    NSArray *names=@[@"None",@"Blue",@"Purple",@"Pink",@"Red",@"Orange",@"Yellow",@"Green",@"Teal",@"Graphite"];
    NSArray *colors=wbTabColors();
    for(NSInteger i=0;i<10;i++){
        BOOL selected=i==style.color;
        NSString *symbol=i?(selected?@"checkmark.circle.fill":@"circle.fill"):(selected?@"circle.slash":@"circle");
        NSImage *image=[NSImage imageWithSystemSymbolName:symbol accessibilityDescription:names[i]];
        NSButton *b=[NSButton buttonWithImage:image target:style action:@selector(pick:)];
        b.bordered=NO;
        b.symbolConfiguration=[NSImageSymbolConfiguration configurationWithPointSize:16 weight:NSFontWeightRegular];
        b.contentTintColor=i?colors[i]:NSColor.secondaryLabelColor;
        b.tag=i;
        b.toolTip=names[i];
        b.frame=NSMakeRect(left+22*(i%5),27-23*(i/5),20,20);
        [box addSubview:b];
    }
    return box;
}
static void wbDecorateTabMenu(NSMenu *menu,NSWindow *key){
    NSMenuItem *close=nil,*others=nil;
    BOOL move=NO,overview=NO;
    for(NSMenuItem *item in menu.itemArray){
        if(item.action==@selector(performClose:))close=item;
        if(item.action==NSSelectorFromString(@"performCloseOtherTabs:"))others=item;
        if(item.action==@selector(moveTabToNewWindow:))move=YES;
        if(item.action==@selector(toggleTabOverview:))overview=YES;
    }
    if(!close || !others || !move || !overview || ![close.target isKindOfClass:NSWindow.class])return;
    NSWindow *target=close.target;
    WBTabStyle *style=wbTabStyle(target);
    if(!style || ![key.tabbedWindows containsObject:target] || key.attachedSheet)return;
    style.snapshot=wbTabOrder(target);
    NSInteger idx=[menu indexOfItem:others];
    NSMenuItem *right=[menu insertItemWithTitle:wb_english()?@"Close Tabs to the Right":@"关闭右侧标签页" action:@selector(choose:) keyEquivalent:@"" atIndex:idx+1];
    [menu addItem:NSMenuItem.separatorItem];
    NSMenuItem *rename=[menu addItemWithTitle:wb_english()?@"Rename Tab...":@"重命名标签页…" action:@selector(choose:) keyEquivalent:@""];
    NSInteger tag=1;
    for(NSMenuItem *item in @[close,others,right,rename]){
        item.target=style;
        item.tag=tag++;
        item.action=@selector(choose:);
        item.enabled=[style validateMenuItem:item];
        if(@available(macOS 26.0,*)){
            item.image=[NSImage imageWithSystemSymbolName:item==rename?@"pencil.line":@"xmark" accessibilityDescription:item.title];
        }
    }
    NSMenuItem *palette=[NSMenuItem new];
    palette.view=wbSwatches(style);
    [menu addItem:palette];
}
static NSButton *wbResetButton(WBTabStyle *style,BOOL standalone){
    static NSImage *icon;
    static dispatch_once_t once;
    dispatch_once(&once,^{
        NSURL *url=[NSBundle.mainBundle URLForResource:@"ResetZoom" withExtension:@"pdf" subdirectory:@"icons"];
        if(url)icon=[[NSImage alloc] initWithContentsOfURL:url];
        icon.template=YES;
    });
    style.templateLoaded=icon!=nil;
    NSString *title=standalone?(wb_english()?@"Reset Split Zoom":@"恢复分屏大小"):(wb_english()?@"Reset Zoom":@"恢复缩放");
    NSImage *image=icon?:[NSImage imageWithSystemSymbolName:@"arrow.down.right.and.arrow.up.left" accessibilityDescription:title];
    NSButton *button=[NSButton buttonWithImage:image target:style action:@selector(unzoom:)];
    button.bordered=NO;
    button.allowsExpansionToolTips=YES;
    button.toolTip=title;
    button.accessibilityLabel=title;
    button.imageScaling=NSImageScaleProportionallyDown;
    return button;
}
static BOOL wbStandaloneZoom(NSWindow *w){
    return w && w!=wbQuick && (w.styleMask&NSWindowStyleMaskTitled) && !wbFullState(w) &&
        (w.titleVisibility==NSWindowTitleVisible || w.toolbar) && w.tabbedWindows.count<2 &&
        !w.tabGroup.tabBarVisible;
}
// In a native group the icon is in the tab accessory stack. With a single
// title, AppKit puts it on the right edge of the titlebar instead.
static void wbShowStandaloneZoom(WBTabStyle *style,BOOL zoom){
    NSWindow *window=style.owner;
    BOOL show=zoom && wbStandaloneZoom(window);
    if(show && style.standaloneReset)
        style.standaloneReset.contentTintColor=window.mainWindow?NSColor.controlAccentColor:NSColor.secondaryLabelColor;
    if(show==style.showAccessory)return;
    style.showAccessory=show;
    dispatch_async(dispatch_get_main_queue(),^{
        NSWindow *w=style.owner;
        if(!w.delegate || style.showAccessory!=show)return;
        if(!show){
            if(!style.zoomAccessory)return;
            NSUInteger index=[w.titlebarAccessoryViewControllers indexOfObjectIdenticalTo:style.zoomAccessory];
            if(style.zoomAccessory && index!=NSNotFound)[w removeTitlebarAccessoryViewControllerAtIndex:index];
            style.zoomAccessory=nil;
            style.standaloneReset=nil;
            return;
        }
        if(!wbStandaloneZoom(w)){style.showAccessory=NO;return;}
        if(style.zoomAccessory)return;
        NSTitlebarAccessoryViewController *controller=[NSTitlebarAccessoryViewController new];
        controller.identifier=@"dev.rustworkbench.app.splitZoom";
        controller.layoutAttribute=NSLayoutAttributeRight;
        CGFloat top=(w.toolbar?9:4)+(NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=26?1:0);
        NSView *box=[[NSView alloc]initWithFrame:NSMakeRect(0,0,30,top*2+20)];
        NSButton *button=wbResetButton(style,YES);
        button.contentTintColor=w.mainWindow?NSColor.controlAccentColor:NSColor.secondaryLabelColor;
        button.frame=NSMakeRect(0,top,20,20);
        button.autoresizingMask=NSViewMinYMargin;
        [box addSubview:button];
        controller.view=box;
        style.standaloneReset=button;
        style.zoomAccessory=controller;
        [w addTitlebarAccessoryViewController:controller];
    });
}
static WBTabStyle *wbSetupTabs(NSWindow *window){
    static dispatch_once_t once;
    dispatch_once(&once,^{
        wbWatchTabClicks();
        [NSNotificationCenter.defaultCenter addObserverForName:@"NSMenuWillOpenNotification" object:nil queue:NSOperationQueue.mainQueue usingBlock:^(NSNotification *note){
            if([note.object isKindOfClass:NSMenu.class] && wbTabStyle(NSApp.keyWindow))
                wbDecorateTabMenu(note.object,NSApp.keyWindow);
        }];
    });
    WBTabStyle *style=[WBTabStyle new];
    style.owner=window;
    objc_setAssociatedObject(window,&wbTabStyleKey,style,OBJC_ASSOCIATION_RETAIN_NONATOMIC);
    style.dot=[[NSView alloc]initWithFrame:NSMakeRect(0,0,6,6)];
    style.dot.wantsLayer=YES;
    style.dot.layer.cornerRadius=3;
    style.label=[NSTextField labelWithString:@""];
    style.reset=wbResetButton(style,NO);
    style.reset.hidden=YES;
    for(NSView *v in @[style.dot,style.reset]){
        CGFloat size=v==style.dot?6:20;
        [v.widthAnchor constraintEqualToConstant:size].active=YES;
        [v.heightAnchor constraintEqualToConstant:size].active=YES;
    }
    NSStackView *stack=[NSStackView stackViewWithViews:@[style.dot,style.label,style.reset]];
    stack.orientation=NSUserInterfaceLayoutOrientationHorizontal;
    stack.alignment=NSLayoutAttributeCenterY;
    stack.spacing=4;
    window.tab.accessoryView=stack;
    return style;
}
uint32_t wb_tab_style(void *ptr,bool zoom,uint32_t *rgb){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!window || window==wbQuick)return 0;
    WBTabStyle *style=wbTabStyle(window);
    if(!style && !zoom && window.tabbedWindows.count<2)return 0;
    if(!style)style=wbSetupTabs(window);
    NSInteger n=wb_tab_index(ptr);
    NSString *key=n>0 && n<=9?wbTabShortcuts[n-1]:@"";
    if(![key isEqual:style.label.stringValue])style.label.stringValue=key;
    NSColor *labelColor=window.keyWindow?NSColor.labelColor:NSColor.secondaryLabelColor;
    if(style.label.textColor!=labelColor)style.label.textColor=labelColor;
    if(style.sourceFont!=wbInterfaceFont || !style.fontReady){
        style.label.font=wbInterfaceFont?[NSFont fontWithDescriptor:wbInterfaceFont.fontDescriptor size:MAX(8,wbInterfaceFont.pointSize-2)]:[NSFont systemFontOfSize:NSFont.smallSystemFontSize];
        style.sourceFont=wbInterfaceFont;
        style.fontReady=YES;
    }
    wbShowStandaloneZoom(style,zoom);
    if(style.reset.hidden==zoom)style.reset.hidden=!zoom;
    if(zoom)style.reset.contentTintColor=window.mainWindow?NSColor.controlAccentColor:NSColor.secondaryLabelColor;
    NSInteger command=style.pending;
    style.pending=0;
    if(command && ![style.pendingOrder isEqual:wbTabOrder(window)])command=0;
    if(command>0 && command<=4){
        if(window.tabGroup.selectedWindow!=window || !style.requested)command=0;
        else command|=style.requested<<8;
    }
    if(command>=10 && command<20){
        style.color=command-10;
        command=0;
    }
    if(style.color){
        NSColor *color=wbTabColors()[style.color];
        if(!style.dot.layer.backgroundColor || !CGColorEqualToColor(style.dot.layer.backgroundColor,color.CGColor))
            style.dot.layer.backgroundColor=color.CGColor;
        *rgb=wbPackedColor(color);
    }else if(style.dot.layer.backgroundColor)style.dot.layer.backgroundColor=NULL;
    return (uint32_t)command;
}
// Supply AppKit's localized color list, leaving matching and ranking to Rust.
void wb_named_colors(void *out,void (*receive)(void *,const char *,uint32_t)){
    NSColorList *list=[NSColorList colorListNamed:@"Apple"];
    for(NSString *name in list.allKeys){
        NSColor *value=[list colorWithKey:name];
        if(value)receive(out,name.lowercaseString.UTF8String,wbPackedColor(value));
    }
}
#ifdef WB_FIXTURES
static NSMenu *wbFixtureTabMenu(NSWindow *current,NSWindow *target){
    NSMenu *menu=[NSMenu new];
    for(NSString *sel in @[@"performClose:",@"performCloseOtherTabs:",@"moveTabToNewWindow:",@"toggleTabOverview:"]){
        NSMenuItem *item=[menu addItemWithTitle:sel action:NSSelectorFromString(sel) keyEquivalent:@""];
        item.target=target;
    }
    wbDecorateTabMenu(menu,current);
    return menu;
}
static BOOL wbFixtureTabAvailability(NSWindow *current){
    if(!testing || current.tabbedWindows.count<2 || current.tabGroup.selectedWindow!=current)return NO;
    NSWindow *first=current.tabbedWindows.firstObject,*last=current.tabbedWindows.lastObject;
    NSMenuItem *enabled=[wbFixtureTabMenu(current,first) itemAtIndex:2];
    NSMenuItem *disabled=[wbFixtureTabMenu(current,last) itemAtIndex:2];
    BOOL modern=NSProcessInfo.processInfo.operatingSystemVersion.majorVersion>=26;
    BOOL valid=enabled.target==wbTabStyle(first) && disabled.target==wbTabStyle(last) &&
        enabled.tag==3 && disabled.tag==3 && enabled.enabled && !disabled.enabled &&
        (enabled.image!=nil)==modern && (disabled.image!=nil)==modern;
    fprintf(stderr,"Tab menu target_current=%d first=%d last=%d icons=%d\n",
        current==first,enabled.enabled,disabled.enabled,enabled.image!=nil);
    return valid;
}
bool wb_fixture_tab_reset(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    WBTabStyle *style=wbTabStyle(window);
    BOOL standalone=window.tabbedWindows.count<2;
    NSButton *button=standalone?style.standaloneReset:style.reset;
    if(testing)fprintf(stderr,"Zoom state eligible=%d shown=%d tabs=%tu bar=%d toolbar=%d title=%ld button=%d attached=%d hidden=%d pending=%ld template=%d size=%s\n",
        wbStandaloneZoom(window),style.showAccessory,window.tabbedWindows.count,window.tabGroup.tabBarVisible,window.toolbar!=nil,
        (long)window.titleVisibility,button!=nil,button.window==window,button.hiddenOrHasHiddenAncestor,(long)style.pending,
        style.templateLoaded && button.image.template,NSStringFromSize(button.bounds.size).UTF8String);
    if(!testing || !button || button.hiddenOrHasHiddenAncestor || style.pending || !style.templateLoaded ||
        !button.image.template || button.window!=window || NSWidth(button.bounds)!=20 || NSHeight(button.bounds)!=20 ||
        NSWidth(button.visibleRect)<1 || NSHeight(button.visibleRect)<1)return false;
    fprintf(stderr,"Zoom button standalone=%d template=1 visible=1 size=20\n",standalone);
    // AppKit runs a nested loop for button highlighting. Click after
    // returning the current GPUI entity borrow to the run loop.
    dispatch_async(dispatch_get_main_queue(),^{[button performClick:nil];});
    return true;
}
bool wb_fixture_tab_style(void *ptr,bool prepare){
    NSWindow *current=[(__bridge NSView *)ptr window];
    NSWindow *other=current.tabbedWindows.firstObject;
    WBTabStyle *a=wbTabStyle(current),*b=wbTabStyle(other);
    if(!testing || !a || !b || current==other || current.tabGroup.selectedWindow!=current)return false;
    if(!prepare){
        fprintf(stderr,"Tab color current=%ld other=%ld keys=%s/%s\n",(long)a.color,(long)b.color,a.label.stringValue.UTF8String,b.label.stringValue.UTF8String);
        return a.color==0 && b.color==4 && b.dot.layer.backgroundColor && a.label.stringValue.length && b.label.stringValue.length;
    }
    if(!wbFixtureTabAvailability(current))return false;
    NSMenu *menu=wbFixtureTabMenu(current,other);
    NSMenuItem *right=[menu itemAtIndex:2];
    if(right.target!=b || right.tag!=3 || menu.numberOfItems!=8)return false;
    [b choose:right];
    BOOL routed=a.pending==3 && a.requested==1;
    a.pending=0;
    for(NSView *v in menu.itemArray.lastObject.view.subviews){
        if([v isKindOfClass:NSButton.class] && v.tag==4){
            [(NSButton *)v performClick:nil];
            return routed && b.pending==14;
        }
    }
    return false;
}
#endif

bool wb_window_restore_allowed(void){
    return wbBaseConfig && ![wbQuickString("window-save-state") isEqual:@"never"];
}
bool wb_save_terminal_windows(void){
    if(!wbBaseConfig)return false;
    NSString *mode=wbQuickString("window-save-state");
    if([mode isEqual:@"always"])return true;
    if([mode isEqual:@"never"])return false;
    return [NSUserDefaults.standardUserDefaults boolForKey:@"NSQuitAlwaysKeepsWindows"];
}
uint8_t wb_restored_tab_color(void *ptr,uint8_t color){
    NSWindow *window=[(__bridge NSView *)ptr window];
    if(!window || window==wbQuick)return 0;
    WBTabStyle *style=wbTabStyle(window);
    if(color>0 && color<wbTabColors().count){
        if(!style)style=wbSetupTabs(window);
        style.color=color;
    }
    return (uint8_t)style.color;
}
bool wb_selected_terminal(void *ptr){
    NSWindow *window=[(__bridge NSView *)ptr window];
    return window && (!window.tabGroup || window.tabGroup.selectedWindow==window);
}
// AppKit adds the tab strip after the window joins a group. Restore the
// entire outer frame after that transition. AppKit can center the group
// during the join, so the current origin is not a saved position.
void wb_finish_restore(void *ptr,double x,double y,double width,double height,int fullscreen){
    NSWindow *w=[(__bridge NSView *)ptr window];
    if(!w)return;
    dispatch_async(dispatch_get_main_queue(),^{
        if(!w.screen || (w.styleMask&NSWindowStyleMaskFullScreen))return;
        [w makeKeyAndOrderFront:nil];
        dispatch_async(dispatch_get_main_queue(),^{
            if(!w.screen || !w.visible || (w.styleMask&NSWindowStyleMaskFullScreen))return;
            // GPUI stores top-left coordinates relative to the display.
            NSRect screen=w.screen.frame;
            NSRect f=NSMakeRect(NSMinX(screen)+x,NSMaxY(screen)-y-height,width,height);
            [w setFrame:[w constrainFrameRect:f toScreen:w.screen] display:YES];
#ifdef WB_FIXTURES
            if(testing)fprintf(stderr,"Restore frame tabs=%lu selected=%d size=%s top_left=%.0f,%.0f requested=%.0f,%.0f\n",w.tabbedWindows.count,w.tabGroup.selectedWindow==w,NSStringFromSize(w.frame.size).UTF8String,NSMinX(w.frame)-NSMinX(screen),NSMaxY(screen)-NSMaxY(w.frame),x,y);
#endif
            if(fullscreen>=0)wbEnterFullscreen(w,fullscreen);
        });
    });
}
