static bool wbFollowMouse;
static ghostty_input_mouse_button_e wbAuxButton(NSInteger n){
    static const ghostty_input_mouse_button_e buttons[]={
        GHOSTTY_MOUSE_LEFT,GHOSTTY_MOUSE_RIGHT,GHOSTTY_MOUSE_MIDDLE,
        GHOSTTY_MOUSE_EIGHT,GHOSTTY_MOUSE_NINE,GHOSTTY_MOUSE_SIX,GHOSTTY_MOUSE_SEVEN,
        GHOSTTY_MOUSE_FOUR,GHOSTTY_MOUSE_FIVE,GHOSTTY_MOUSE_TEN,GHOSTTY_MOUSE_ELEVEN
    };
    return n>=0 && n<11?buttons[n]:GHOSTTY_MOUSE_UNKNOWN;
}
static BOOL wbBeginDefinition(NSInteger *previous,NSInteger stage,BOOL enabled){
    if(*previous>=2)return NO;
    *previous=stage;
    return stage==2 && enabled;
}
static NSPoint wbScrollDelta(BOOL precise,double x,double y){
    double factor=precise?2:1;
    return NSMakePoint(x*factor,y*factor);
}
static int wbScrollFlags(BOOL precise,NSEventPhase phase){
    int momentum=GHOSTTY_MOUSE_MOMENTUM_NONE;
    switch(phase){
        case NSEventPhaseBegan:momentum=GHOSTTY_MOUSE_MOMENTUM_BEGAN;break;
        case NSEventPhaseStationary:momentum=GHOSTTY_MOUSE_MOMENTUM_STATIONARY;break;
        case NSEventPhaseChanged:momentum=GHOSTTY_MOUSE_MOMENTUM_CHANGED;break;
        case NSEventPhaseEnded:momentum=GHOSTTY_MOUSE_MOMENTUM_ENDED;break;
        case NSEventPhaseCancelled:momentum=GHOSTTY_MOUSE_MOMENTUM_CANCELLED;break;
        case NSEventPhaseMayBegin:momentum=GHOSTTY_MOUSE_MOMENTUM_MAY_BEGIN;break;
        default:break;
    }
    return (precise?1:0)|(momentum<<1);
}
static NSCursor *wbTerminalCursor(ghostty_action_mouse_shape_e shape){
    switch(shape){
        case GHOSTTY_MOUSE_SHAPE_DEFAULT:return NSCursor.arrowCursor;
        case GHOSTTY_MOUSE_SHAPE_TEXT:return NSCursor.IBeamCursor;
        case GHOSTTY_MOUSE_SHAPE_GRAB:return NSCursor.openHandCursor;
        case GHOSTTY_MOUSE_SHAPE_GRABBING:return NSCursor.closedHandCursor;
        case GHOSTTY_MOUSE_SHAPE_POINTER:return NSCursor.pointingHandCursor;
        case GHOSTTY_MOUSE_SHAPE_W_RESIZE:return NSCursor.resizeLeftCursor;
        case GHOSTTY_MOUSE_SHAPE_E_RESIZE:return NSCursor.resizeRightCursor;
        case GHOSTTY_MOUSE_SHAPE_N_RESIZE:return NSCursor.resizeUpCursor;
        case GHOSTTY_MOUSE_SHAPE_S_RESIZE:return NSCursor.resizeDownCursor;
        case GHOSTTY_MOUSE_SHAPE_NS_RESIZE:return NSCursor.resizeUpDownCursor;
        case GHOSTTY_MOUSE_SHAPE_EW_RESIZE:return NSCursor.resizeLeftRightCursor;
        case GHOSTTY_MOUSE_SHAPE_VERTICAL_TEXT:return NSCursor.IBeamCursorForVerticalLayout;
        case GHOSTTY_MOUSE_SHAPE_CONTEXT_MENU:return NSCursor.contextualMenuCursor;
        case GHOSTTY_MOUSE_SHAPE_CROSSHAIR:return NSCursor.crosshairCursor;
        case GHOSTTY_MOUSE_SHAPE_NOT_ALLOWED:return NSCursor.operationNotAllowedCursor;
        default:return nil;
    }
}
bool wb_take_hover_focus(void *ptr){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.hoverFocus)return false;
    v.hoverFocus=NO;
    return wbFollowMouse && v.inside && v.window.keyWindow && !v.window.attachedSheet && !v.hiddenOrHasHiddenAncestor;
}
#ifdef WB_FIXTURES
bool wb_fixture_pointer(void *ptr,int stage){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!testing || !v.surface || !v.window)return false;
    BOOL control=stage==5;
    NSEvent *event=[NSEvent mouseEventWithType:control?NSEventTypeLeftMouseDown:NSEventTypeRightMouseDown location:[v convertPoint:NSMakePoint(20,20) toView:nil] modifierFlags:control?NSEventModifierFlagControl:0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:v.window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:0];
    if(control){
        BOOL blocked=ghostty_surface_mouse_captured(v.surface) && ![v menuForEvent:event];
        fprintf(stderr,"Pointer captured=%d\n",blocked);
        // Exercise the real Zig grid with SGR 7, including a drag beginning
        // inside a wide glyph, a reverse drag and adjacent unselected text.
        double left,baseline;
        if(!readCells(v,0,0,0,&left,&baseline))return false;
        CGFloat step=ghostty_surface_size(v.surface).cell_width_px/MAX(1,v.window.backingScaleFactor);
        NSString *(^run)(CGFloat,CGFloat)=^NSString *(CGFloat a,CGFloat b){
            ghostty_text_s text={0};
            if(!ghostty_surface_read_inverse_run(v.surface,left+a*step,baseline,left+b*step,baseline,&text))return nil;
            NSString *value=[[NSString alloc] initWithBytes:text.text length:text.text_len encoding:NSUTF8StringEncoding];
            ghostty_surface_free_text(v.surface,&text);
            return value;
        };
        BOOL inverse=[run(1.5,9.5) isEqual:@"中文Search"] && [run(9.5,1.5) isEqual:@"中文Search"]
            && !run(12,15) && !ghostty_surface_has_selection(v.surface);
        fprintf(stderr,"Pointer inverse_run=%d\n",inverse);
        return blocked && inverse;
    }
    NSMenu *menu=[v menuForEvent:event];
    NSMenuItem *(^item)(NSString *)=^NSMenuItem *(NSString *cmd){
        for(NSMenuItem *it in menu.itemArray)if([it.representedObject isEqual:cmd])return it;
        return nil;
    };
    if(stage==12){
        NSMenuItem *down=item(@"new_split:down");
        return down && [NSApp sendAction:down.action to:down.target from:down];
    }
    if(stage==10){
        NSInteger previous=0;
        BOOL force=!wbBeginDefinition(&previous,1,YES) && wbBeginDefinition(&previous,2,YES) &&
            !wbBeginDefinition(&previous,1,YES) && !wbBeginDefinition(&previous,2,YES);
        previous=0;
        force=force && !wbBeginDefinition(&previous,2,NO) && !wbBeginDefinition(&previous,2,YES);
        previous=0;
        force=force && wbBeginDefinition(&previous,2,YES);
        BOOL wheel=NSEqualPoints(wbScrollDelta(YES,0.25,-4.5),NSMakePoint(0.5,-9)) &&
            NSEqualPoints(wbScrollDelta(NO,-1,3),NSMakePoint(-1,3));
        const NSEventPhase phases[]={NSEventPhaseNone,NSEventPhaseBegan,NSEventPhaseStationary,
            NSEventPhaseChanged,NSEventPhaseEnded,NSEventPhaseCancelled,NSEventPhaseMayBegin};
        for(int j=0;j<7;j++)wheel=wheel && wbScrollFlags(NO,phases[j])==j*2 && wbScrollFlags(YES,phases[j])==j*2+1;
        fprintf(stderr,"Pointer wheel_phases=%d pressure_once=%d\n",wheel,force);
        BOOL mapped=wheel && force && wbAuxButton(2)==GHOSTTY_MOUSE_MIDDLE && wbAuxButton(3)==GHOSTTY_MOUSE_EIGHT &&
           wbAuxButton(4)==GHOSTTY_MOUSE_NINE && wbAuxButton(7)==GHOSTTY_MOUSE_FOUR &&
           wbAuxButton(15)==GHOSTTY_MOUSE_UNKNOWN && wbScrollFlags(YES,NSEventPhaseChanged)==7 &&
           wbScrollFlags(NO,NSEventPhaseNone)==0 && wbScrollFlags(YES,NSEventPhaseEnded)==9 &&
           wbTerminalCursor(GHOSTTY_MOUSE_SHAPE_POINTER)==NSCursor.pointingHandCursor;
        BOOL populated=!item(@"copy_to_clipboard") && item(@"paste_from_clipboard") && item(@"close_surface") &&
            item(@"inspector:toggle") && item(@"prompt_tab_title") && item(@"prompt_surface_title");
        NSMenuItem *toggle=item(@"toggle_readonly");
        BOOL changed=toggle && [NSApp sendAction:toggle.action to:toggle.target from:toggle] && v.locked;
        if(changed)[NSApp sendAction:toggle.action to:toggle.target from:toggle];
        fprintf(stderr,"Pointer mapping=%d menu=%d readonly=%d\n",mapped,populated,changed&&!v.locked);
        return mapped && populated && changed && !v.locked && wbFixtureLinks();
    }
    return false;
}
#endif
