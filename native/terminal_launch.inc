// Terminal creation and inheritance. Returned NSViews transfer one retained reference to the Rust pane.
// Copy the snapshot before the parent can close or another tab gains focus.
float wb_inherit_shell(void *ptr,ghostty_surface_context_e context,void *out,void (*receive)(void *,const uint8_t *,size_t)){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    if(!v.surface)return 0;
    ghostty_surface_config_s cfg=ghostty_surface_inherited_config(v.surface,context);
    if(cfg.working_directory){
        // embedded.zig newSurfaceOptions returns a caller-owned dupeSentinel.
        size_t len=strlen(cfg.working_directory);
        receive(out,(const uint8_t *)cfg.working_directory,len);
        ghostty_string_free((ghostty_string_s){.ptr=cfg.working_directory,.len=len,.sentinel=true});
    }
    return cfg.font_size;
}
static void wbRememberStart(void *ptr,const uint8_t *bytes,size_t length){
    WBTerminal *v=(__bridge WBTerminal *)ptr;
    NSString *path=[[NSString alloc] initWithBytes:bytes length:length encoding:NSUTF8StringEncoding];
    if(path.isAbsolutePath && [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location==NSNotFound)
        v.startingDirectory=path;
}
static NSString *wbLaunchDirectory(NSString *known,bool inherited){
    if(known || !inherited)return known;
    // working-directory=inherit leaves the child's chdir unset. Read the
    // process directory, never PWD, solely as a metadata fallback.
    NSString *path=NSFileManager.defaultManager.currentDirectoryPath;
    return path.isAbsolutePath && [path rangeOfCharacterFromSet:NSCharacterSet.controlCharacterSet].location==NSNotFound?path:nil;
}
#ifdef WB_FIXTURES
bool wb_fixture_launch_cwd(bool inherited,const char *known,const char *expected){
    @autoreleasepool{
        NSString *actual=wbLaunchDirectory(known?[NSString stringWithUTF8String:known]:nil,inherited);
        return expected?[actual isEqual:[NSString stringWithUTF8String:expected]]:actual==nil;
    }
}
#endif

static bool wbApplyConfiguration(void *,ghostty_surface_config_s *);
static const ghostty_env_var_s wbQuickFlag={.key="GHOSTTY_QUICK_TERMINAL",.value="1"};
// Script environment arrays are heap-owned by the caller. Override the
// script's value, including any duplicates, without modifying other keys.
static bool wbQuickScriptEnvironment(ghostty_surface_config_s *cfg){
    if(cfg->env_var_count>=SIZE_MAX/sizeof(ghostty_env_var_s))return false;
    bool found=false;
    for(size_t i=0;i<cfg->env_var_count;i++){
        if(strcmp(cfg->env_vars[i].key,wbQuickFlag.key))continue;
        cfg->env_vars[i]=wbQuickFlag;
        found=true;
    }
    if(found)return true;
    ghostty_env_var_s *entries=realloc(cfg->env_vars,(cfg->env_var_count+1)*sizeof(*entries));
    if(!entries)return false;
    cfg->env_vars=entries;
    entries[cfg->env_var_count++]=wbQuickFlag;
    return true;
}
#ifdef WB_FIXTURES
bool wb_fixture_quick_environment(void){
    const ghostty_env_var_s input[]={
        {.key="UNCHANGED",.value="保留"},
        {.key="GHOSTTY_QUICK_TERMINAL",.value="0"},
        {.key="GHOSTTY_QUICK_TERMINAL",.value="conflict"}
    };
    for(size_t n=0;n<=3;n++){
        ghostty_surface_config_s cfg={.env_var_count=n};
        if(n){
            cfg.env_vars=malloc(n*sizeof(*input));
            if(!cfg.env_vars)return false;
            memcpy(cfg.env_vars,input,n*sizeof(*input));
        }
        bool valid=wbQuickScriptEnvironment(&cfg) && cfg.env_var_count==(n<2?n+1:n);
        for(size_t i=0;valid && i<cfg.env_var_count;i++){
            ghostty_env_var_s expected=n && !i?input[0]:wbQuickFlag;
            valid=!strcmp(cfg.env_vars[i].key,expected.key) && !strcmp(cfg.env_vars[i].value,expected.value);
        }
        free(cfg.env_vars);
        if(!valid)return false;
    }
    ghostty_surface_config_s invalid={.env_var_count=SIZE_MAX};
    return !wbQuickScriptEnvironment(&invalid);
}
#endif
// The returned retained object is released by wb_release after detaching it.
#ifdef WB_FIXTURES
static BOOL wbFailNextTerminal;
bool wb_fixture_fail_next_terminal(void){
    if(!testing || !getenv("WB_KEY_BADGE") || wbFailNextTerminal)return false;
    wbFailNextTerminal=YES;
    return true;
}
#endif
static void *wbMakeTerminal(const char *directory, bool smoke, unsigned fixture,const char *cli,const char *command,const char *initial,void *request,ghostty_surface_context_e context,float fontSize,bool quick) {
#ifdef WB_FIXTURES
    if(testing && smoke && wbFailNextTerminal){wbFailNextTerminal=NO;return NULL;}
#endif
    WBTerminal *v=[[WBTerminal alloc] initWithFrame:NSMakeRect(0,0,720,280)];
    ghostty_surface_config_s cfg=ghostty_surface_config_new();
    cfg.platform_tag=GHOSTTY_PLATFORM_MACOS;
    cfg.platform.macos.nsview=(__bridge void *)v;
    cfg.userdata=(__bridge void *)v;
    cfg.scale_factor=NSScreen.mainScreen.backingScaleFactor;
    cfg.context=context;
    cfg.font_size=fontSize;
    cfg.working_directory=directory;
    // An empty cli marks the interactive project shell. Keep its normal
    // startup settings. Commands supplied later by AppleScript are separate.
    cfg.managed_command=command && (!cli || *cli) && !request;
    v.startingDirectory=directory?[NSString stringWithUTF8String:directory]:nil;
    if(initial){cfg.initial_input=initial;cfg.wait_after_command=true;}
    // In smoke mode no interactive shell receives test input.
#ifdef WB_FIXTURES
    ghostty_env_var_s peer={.key="WB_KITTY_EXE",.value=NSBundle.mainBundle.executablePath.fileSystemRepresentation};
    v.imeTest=smoke && fixture==1;
    v.offscreenScroll=testing && smoke && ((fixture==2 && getenv("WB_SCROLL_LAYOUT")) ||
        getenv("WB_SURFACE_OPTIONS") || getenv("WB_GRAB_LAYOUT") ||
        (getenv("WB_SCREENSHOTS") && getenv("WB_CAPTURE_TERMINAL_FRAMES")));
    if(v.offscreenScroll && getenv("WB_SCROLL_LAYOUT"))fprintf(stderr,"Scroll layout offscreen=1 foreground_test=0\n");
    ghostty_env_var_s schemeOut={.key="WB_SCHEME_FILE",.value=NULL};
    if(smoke && testing && getenv("WB_SCHEME_TEST")){
        NSString *dir=[NSString stringWithUTF8String:getenv("WB_SCHEME_TEST")];
        schemeOut.value=[dir stringByAppendingPathComponent:@(created+1).stringValue].fileSystemRepresentation;
    }
#ifdef WB_STARTUP_METRICS
    if(smoke && testing) {
        cfg.command=getenv("WB_SCROLL_METRICS")
            ? "/bin/sh -c '/usr/bin/seq 1 8000; echo WBReady321; exec /bin/cat'"
            : "/usr/bin/env PS1=WBReady321 /bin/zsh -fi";
    } else
#endif
    if(smoke && testing && getenv("WB_SURFACE_OPTIONS") && created>=2){
        // The options regression controls a private config, with its own
        // command, env, input, and wait-after-command settings.
        cfg.command=NULL;
    }else if(smoke && testing && schemeOut.value){
        cfg.command="/bin/zsh -f -c 'stty raw -echo || exit 90; "
            "printf \"\\033[?2031h\\033[?996n\"; "
            "while IFS= read -r -d n report; do "
            "print -r -- \"$report\" >> \"$WB_SCHEME_FILE\"; done'";
        cfg.env_vars=&schemeOut;cfg.env_var_count=1;
    }else if(smoke && testing && getenv("WB_KITTY_TEST")){
        cfg.command="/bin/sh -c 'exec \"$WB_KITTY_EXE\" --kitty-peer'";
        cfg.env_vars=&peer;cfg.env_var_count=1;
    }else if(smoke) {
        switch(fixture) {
            case 1: cfg.command="/bin/sh -c 'stty raw -echo && exec /bin/cat'"; break;
            case 2: cfg.command="/bin/sh -c 'sleep 1; /usr/bin/seq 1 100000; echo M0-END-100000; exec /bin/cat'"; break;
            case 3: cfg.command="/bin/sh -c 'exit 37'"; break;
            default:
                // An explicit surface command forces wait-after-command. Use the
                // isolated config's cat for the normal shell exit checks.
                if(testing && wbHasCommandLine && !strcmp(getenv("WB_PROJECT_REQUEST") ?: "", "shell-cli")){
                    // The isolated regression supplies its own -e command.
                    break;
                }
                if(testing && !command && directory && getenv("WB_SERVICE_TEST")){
                    cfg.command="/bin/sh -c 'if test -f selected.command; then pwd -P > service-cwd; fi; exec /bin/cat'";
                }else if(testing && !command && directory && getenv("WB_MANAGED_TEST")){
                    cfg.command="/bin/sh -c 'IFS= read -r first && test \"$first\" = WB-LOGIN-INPUT && "
                        "test -f 编辑.txt && test -z \"$GHOSTTY_QUICK_TERMINAL$WORKBENCH_CLI$WORKBENCH_PROJECT\" && "
                        "echo NORMAL > .git/ordinary-ok; exec /bin/cat'";
                }else if(quick && testing && getenv("WB_QUICK_TEST")){
                    cfg.initial_input="quick-input\n";
                    cfg.command="/bin/sh -c 'IFS= read -r first && test \"$first\" = quick-input || exit 89; "
                        "IFS= read -r line || exit 90; test \"$GHOSTTY_QUICK_TERMINAL\" = 1 && test \"$WB_QUICK_BASE\" = kept || exit 91; "
                        "echo QUICK-ENV; pwd -P; exec /bin/cat'";
                }else if(!directory && testing && getenv("WB_QUICK_TEST")){
                    cfg.command="/bin/sh -c 'IFS= read -r first && test \"$first\" = ordinary-input || exit 92; "
                        "test \"$GHOSTTY_QUICK_TERMINAL\" = ordinary-test && test \"$WB_QUICK_BASE\" = kept || exit 93; "
                        "echo ORDINARY-ENV; exec /bin/cat'";
                }else if(getenv("WB_PROJECT_REQUEST") && [v.startingDirectory.lastPathComponent isEqual:@"源代码"])
                    cfg.command="/bin/sh -c 'test -f 例子.txt && echo RestoredFileHere; exec /bin/cat'";
                else if(initial)cfg.command="/bin/zsh -f";
                else if(!wbConfiguredCat || wbConfiguredCat!=wbBaseConfig)cfg.command="/bin/cat";
                break;
        }
    }
#else
    if(smoke||fixture)return NULL;
#endif
    if(cli && command)cfg.command=command;
    if (!cli && command) {
        cfg.context=GHOSTTY_SURFACE_CONTEXT_SPLIT;
        cfg.command=command;
        cfg.wait_after_command=true;
    }
    ghostty_env_var_s quickFlag=wbQuickFlag;
    if(request){
        // wbApplyConfiguration allocates exactly the script's entry count.
        // Never pass a stack array or a prepopulated count to it.
        cfg.env_vars=NULL;
        cfg.env_var_count=0;
        if(!wbApplyConfiguration(request,&cfg) || (quick && !wbQuickScriptEnvironment(&cfg))){
            free(cfg.env_vars);
            return NULL;
        }
    }else if(quick){
        cfg.env_vars=&quickFlag;
        cfg.env_var_count=1;
    }
    v.surface=ghostty_surface_new(engine,&cfg);
    if(request)free(cfg.env_vars);
    if(!v.surface) return NULL;
    wbStartPressMonitor();
    [v registerForDraggedTypes:@[NSPasteboardTypeString,NSPasteboardTypeFileURL]];
    if(!v.startingDirectory){
        // This is the child's own initial pwd even if no subsequent terminal
        // is allowed to inherit it. The snapshot has a length, not a sentinel.
        ghostty_string_s pwd=ghostty_surface_pwd(v.surface);
        bool inherited=!directory && !pwd.ptr;
        if(pwd.ptr && pwd.len)wbRememberStart(cfg.userdata,(const uint8_t *)pwd.ptr,pwd.len);
        ghostty_string_free(pwd);
        if(!v.startingDirectory)wb_cwd(cfg.userdata,cfg.userdata,wbRememberStart);
        v.startingDirectory=wbLaunchDirectory(v.startingDirectory,inherited);
    }
    ++created;
    return (__bridge_retained void *)v;
}
// A launch failure still owns a project tab and its GPUI focus handle.
// Keep the view detached and surface-less until the user chooses a launch.
// In particular there is no shell, PTY, input target or child to shut down.
void *wb_terminal_launcher(void) {
    return (__bridge_retained void *)[[WBTerminal alloc] initWithFrame:NSZeroRect];
}
void *wb_terminal(const char *directory,bool smoke,unsigned fixture,const char *cli,const char *command,const char *initial,void *request,bool quick){
    return wbMakeTerminal(directory,smoke,fixture,cli,command,initial,request,
        quick?GHOSTTY_SURFACE_CONTEXT_SPLIT:GHOSTTY_SURFACE_CONTEXT_WINDOW,0,quick);
}
void *wb_child_shell(const char *directory,bool smoke,ghostty_surface_context_e context,float fontSize,bool quick){
    return wbMakeTerminal(directory,smoke,0,NULL,NULL,NULL,NULL,context,fontSize,quick);
}
