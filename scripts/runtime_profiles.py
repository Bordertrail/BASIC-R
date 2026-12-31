"""Compare isolated Ghostty sessions with only one setting changed."""
import json
import re
import struct
import zlib

import os
from pathlib import Path

groups = ["startup", "platform", "blink", "synthetic", "plain", "vt", "clipboard", "pointer", "shell", "native", "notify", "paste", "graphics", "scroll", "variable", "face", "lines", "color", "image", "cursor", "style"]

if "WB_RUNTIME_GROUPS" in os.environ:
    chosen = [name.strip() for name in os.environ["WB_RUNTIME_GROUPS"].split(",")]
    unknown = set(chosen) - set(groups) - {"engine"}
    if unknown:
        raise ValueError(f"Unknown runtime groups: {sorted(unknown)}")
    if "plain" in chosen and "synthetic" not in chosen[:chosen.index("plain")]:
        raise ValueError("Run synthetic before plain to compare two fresh processes")
    groups = chosen

def png(path):
    def chunk(tag, payload):
        return struct.pack(">I",len(payload))+tag+payload+struct.pack(">I",zlib.crc32(tag+payload))
    pixels=b"".join(b"\0"+bytes([32,y*6,233])*80 for y in range(40))
    path.write_bytes(b"\x89PNG\r\n\x1a\n"+chunk(b"IHDR",struct.pack(">IIBBBBB",80,40,8,2,0,0,0))+
                     chunk(b"IDAT", zlib.compress(pixels))+chunk(b"IEND",b""))

def prepare(project,group):
    root=project/".runtime"
    root.mkdir()
    if group=="variable":
        inputs=Path(os.environ.get("BASIC_R_BUILD_ROOT") or ".")
        fonts=list((inputs/".cache/ghostty/zig-pkg").glob("*/fonts/variable/JetBrainsMono*.ttf"))
        assert len(fonts)==2,fonts
        for font in fonts:
            (root/("italic.ttf" if "Italic" in font.name else "normal.ttf")).symlink_to(font.resolve())
    print("Runtime group",group,flush=True)
    cases=[]
    normal="V7 WWW MMMMM 000 != -> === 🌍 👨‍👩‍👧‍👦 #️⃣ abc"
    styles="\r\n".join(f"\x1b[0;{style}m{normal}\x1b[0m" for style in ("0","1","3","1;3","2"))
    marks="\r\n".join(f"\x1b[{style}m{normal}\x1b[0m" for style in ("4","9","53"))
    colors="\r\n"+"".join(f"\x1b[48;5;{i}m  \x1b[0m" for i in range(24))
    common=f"""env = WB_CASE={root}
font-size = 16
foreground = eeeeee
background = 101010
cursor-style-blink = false
cursor-color = ef7612
window-padding-x = 6
window-padding-y = 5
shell-integration = none
"""
    def add(name,options="",body=styles,action="",base=0):
        i=len(cases)
        config=common+f"""command = /bin/sh -c 'stty raw -echo; /bin/cat "$WB_CASE/{i}.txt"; exec /bin/cat >> "$WB_CASE/{i}.out"'
"""+options+"\n"
        (root/f"{i}.conf").write_text(config)
        (root/f"{i}.txt").write_bytes(("\x1b[2J\x1b[H\x1b[?25l"+body).encode())
        (root/f"{i}.action").write_text(action)
        cases.append((name,base))
        return i
    def batch(text,config,values):
        baseline=add("base",config,text,base=None)
        add("same",config,text,base=baseline)
        for name,value in values.items():
            add(name,config+f"\n{name} = {value}",text,base=baseline)
    if group=="startup":
        (root/"start.conf").write_text("""initial-command = /bin/sh -c 'echo startup >> "$WB_RUNTIME_TEST/first"; exec /bin/cat'
""")
        add("initial-command","","V7",base=None)
    elif group=="platform":
        text="V7 platform"
        i=add("base","",text,base=None)
        for option,value in (("language","de"),("window-show-tab-bar","always"),
            ("window-titlebar-background","ff8800"),("window-titlebar-foreground","00ff00"),("app-notifications","false")):
            add(option,f"{option} = {value}",text,base=i)
    elif group=="engine":
        text="".join(f"V7 line {i:05} repeated text for history\r\n" for i in range(14000))
        for name,opt in (("disabled","scrollback-compression = false\nwindow-vsync = false"),
                 ("enabled","scrollback-compression = true\nwindow-vsync = true")):
            add(name,opt,text,base=None)
        for radius in (8,24):
            add("blur"+str(radius),f"background-opacity = 0.72\nbackground-blur = {radius}",body="V7",base=None)
    elif group=="blink":
        for name,setting in (("cursor-style-blink","true"),("steady","false")):
            add(name,"cursor-style-blink = "+setting,"V7\x1b[?25h",base=None)
        for name,value in [("stationary","false"),("cursor-click-to-move","true")]:
            add(name,"cursor-click-to-move = "+value,"\x1b]133;A;cl=line\x07>\x1b]133;B\x07V7abcdefgh","@click",None)
    elif group in ("synthetic","plain"):
        # The grid cache is shared across panes. Compare two cold starts.
        config="font-family = Monaco\nfont-family-italic = WBMissingFont\nfont-family-bold = WBMissingFont\nfont-family-bold-italic = WBMissingFont"
        add("anchor","",styles,base=None)
        add(group,config+"\nfont-synthetic-style = "+("true" if group=="synthetic" else "false"),styles,base=None)
    elif group=="vt":
        seq="V7\x1b]2;CaseTitle\x07\x1b[21t\x05\x1b]10;?\x07\x1b[7;1;1;1;1;2*y"
        for name,value in [("base",""),("title-report","title-report = true"),("enquiry-response","enquiry-response = ready"),
                ("osc-color-report-format","osc-color-report-format = 8-bit"),("vt-xt-checksum-report","vt-xt-checksum-report = true"),
                ("vt-xt-checksum-extension","vt-xt-checksum-report = true\nvt-xt-checksum-extension = no-negate"),
                ("title","title-report = true\ntitle = FixedTitle")]:
            add(name,value,seq,base=None)
        for name,value in [("key",""),("vt-kam-allowed","vt-kam-allowed = true"),("mouse-hide-while-typing","mouse-hide-while-typing = true")]:
            add(name,value,"V7\x1b[2h","@key",None)
    elif group=="clipboard":
        add("clear","","V7","@clear",None)
        for name,opt in [("copy-on-select","copy-on-select = clipboard"),("clipboard-codepoint-map","clipboard-codepoint-map = U+2500=U+002D"),
                ("trim",""),("clipboard-trim-trailing-spaces","clipboard-trim-trailing-spaces = false")]:
            add(name,opt,"V7─   \r\nEND","select_all"+("" if name=="copy-on-select" else "\ncopy_to_clipboard"),None)
        for name,opt in [("denied","clipboard-write = deny"),("clipboard-write-limit-bytes","clipboard-write = allow\nclipboard-write-limit-bytes = 2"),("large","clipboard-write = allow\nclipboard-write-limit-bytes = 64"),
                ("clipboard-write","clipboard-write = allow"),("refuse","clipboard-read = deny"),("clipboard-read","clipboard-read = allow")]:
            if name in ("clipboard-write-limit-bytes","large"):
                add(name,opt,"V7\x1b]5522;type=write\x1b\\\x1b]5522;type=wdata:mime=dGV4dC9wbGFpbg==;V0JfV1JJVEU=\x1b\\\x1b]5522;type=wdata\x1b\\",base=None)
            else:
                add(name,opt,"V7\x1b]52;c;"+("?" if "clipboard-read" in opt else "VjdDTElQ")+"\x07",base=None)
        for name,opt in [("ignore","right-click-action = ignore"),("right-click-action","right-click-action = paste"),
                         ("middle-click-action","middle-click-action = clipboard-paste")]:
            add(name,opt,"V7","@middle" if "middle" in name else "@right",None)
    elif group=="pointer":
        for name,opt,action in [("click","","@click"),("mouse-reporting","mouse-reporting = false","@click"),
             ("bypass","mouse-shift-capture = never","@shift"),("mouse-shift-capture","mouse-shift-capture = always","@shift")]:
            add(name,opt,"V7 K\x1b[?1000h\x1b[?1006h",action,None)
        for name,opt in [("word",""),("selection-word-chars","selection-word-chars = .")]:
            add(name,"copy-on-select = clipboard\n"+opt,"V7.abc.def","@double",None)
    elif group=="shell":
        (root/"nested.conf").write_text("enquiry-response = nested\n")
        add("config-file",f"config-file = {root}/nested.conf","V7\x05",base=None)
        for name,opt in [("none",""),("shell-integration","shell-integration = zsh"),("shell-integration-features","shell-integration = zsh\nshell-integration-features = no-title")]:
            i=add(name,opt,base=None)
            (root/f"{i}.conf").write_text(common+opt+f"""
env = HOME={root}
command = /bin/zsh -i
input = raw:print V7; print -r -- "$GHOSTTY_SHELL_FEATURES/${{+functions[_ghostty_precmd]}}" > "$WB_CASE/{i}.out"\\n
""")
    elif group=="native":
        for name,settings,action in (
            ("window","window-width = 91\nwindow-height = 38",""),
            ("window-width","window-width = 105\nwindow-height = 38",""),
            ("window-height","window-width = 91\nwindow-height = 47",""),
            ("keybind","keybind = global:ctrl+super+alt+shift+f19=new_window",""),
            ("restore","",""),
            ("control","","@control"),
            ("key-remap","key-remap = ctrl=shift","@control"),
            ("option","macos-option-as-alt = false","@option"),
            ("macos-option-as-alt","macos-option-as-alt = left","@option"),
            ("nofocus","","@focus"),
            ("focus-follows-mouse","focus-follows-mouse = true","@focus"),
            ("repeat","copy-on-select = clipboard\nclick-repeat-interval = 3000","@slow"),
            ("click-repeat-interval","copy-on-select = clipboard\nclick-repeat-interval = 1","@slow")
        ):
            add(name,settings,"V7abcde",action,None)
    elif group=="notify":
        import wave
        for i,length in enumerate((800,1600)):
            with wave.open(str(root/f"{i}.wav"),"wb") as f:
                f.setparams((1,2,8000,0,"NONE",""))
                f.writeframes(bytes(length*2))
        for name,sound,volume in (("bell",0,0.2),("bell-audio-path",1,0.2),("bell-audio-volume",1,0.7)):
            add(name,f"bell-features = audio,no-attention\nbell-audio-path = {root}/{sound}.wav\nbell-audio-volume = {volume}","V7\x07",base=None)
        for name,value in (("off","false"),("desktop-notifications","true")):
            i=add(name,"desktop-notifications = "+value,"V7","@notify",None)
            config=root/f"{i}.conf"
            config.write_text(config.read_text().replace("exec /bin/cat >>",r"""/bin/dd bs=1 count=1 >/dev/null 2>&1; printf "\033]9;WBnotice\007"; exec /bin/cat >>"""))
    elif group=="paste":
        for name,opt,bracket in (("protected","",False),("clipboard-paste-protection","clipboard-paste-protection = false",False),
                ("bracket","",True),("clipboard-paste-bracketed-safe","clipboard-paste-bracketed-safe = false",True)):
            add(name,opt,"V7"+("\x1b[?2004h" if bracket else ""),"@paste",None)
    elif group=="graphics":
        import base64
        img=base64.b64encode(b"\xff\x00\x44"*64*64).decode()
        kitty=f"V7\x1b_Ga=T,f=24,s=64,v=64,i=75;{img}\x1b\\"
        add("kitty","",kitty,base=None)
        add("image-storage-limit","image-storage-limit = 0",kitty)
        shader=root/"phase.glsl"
        shader.write_text("void mainImage(out vec4 c,in vec2 f){c=texture(iChannel0,f/iResolution.xy);c.r=fract(iTime);}")
        for name,option in (("fixed","false"),("custom-shader-animation","always")):
            add(name,f"custom-shader = {shader}\ncustom-shader-animation = {option}","V7",base=None)
    elif group=="scroll":
        text="".join(f"V7 line {i:05}\r\n" for i in range(6000))
        for name,opt,action in [("single","mouse-scroll-multiplier = 1","@scroll"),
                  ("mouse-scroll-multiplier","mouse-scroll-multiplier = 5","@scroll"),
                  ("tail","scroll-to-bottom = keystroke","@tail"),
                  ("scroll-to-bottom","scroll-to-bottom = no-keystroke","@tail")]:
            add(name,opt,text,action,None)
    elif group=="variable":
        batch(styles,"font-family = JetBrains Mono",{"font-variation"+suffix:"wght=150" for suffix in ("","-bold","-italic","-bold-italic")})
    elif group=="face":
        batch(styles,"",{"font-family"+suffix:"Menlo" for suffix in ("","-bold","-italic","-bold-italic")}|
              {"font-size":"21","font-feature":"-calt","font-codepoint-map":"U+004D=Menlo",
               "font-thicken":"true","alpha-blending":"linear","grapheme-width-method":"legacy",
               "faint-opacity":"0.15","adjust-font-baseline":"4"})
    elif group=="lines":
        batch(marks+"\r\n┌─────┐│━▌\uf013\uf121","",{"adjust-"+key:"4" for key in (
            "underline-position","underline-thickness","strikethrough-position","strikethrough-thickness",
            "overline-position","overline-thickness","box-thickness")}|{"adjust-icon-height":"-60%"})
        batch(normal,"font-thicken = true",{"font-thicken-strength":"32"})
    elif group=="color":
        text="\x1b[48;2;44;88;210mV7\x1b[0m\x1b[38;2;26;26;26mWWWWWWW\x1b[0m"+colors
        batch(text,"palette = 1=#13ee15",{"minimum-contrast":"5","palette-generate":"true",
             "window-padding-balance":"true","window-padding-color":"extend","window-colorspace":"display-p3"})
        batch(text,"background = fefefe\nforeground = 010101\npalette = 1=#13ee15\npalette-generate = true",{"palette-harmonious":"true"})
        batch(text,"background-opacity = 0.45",{"background-opacity-cells":"true"})
    elif group=="image":
        png(root/"small.png")
        config=f"background-image = {root}/small.png\nbackground-image-fit = none"
        add("base",body=normal,base=None)
        i=add("background-image",config,normal)
        add("same",config,normal,base=i)
        for name,value in [("opacity","0.2"),("position","bottom-left"),("fit","cover"),("repeat","true")]:
            add("background-image-"+name,config+f"\nbackground-image-{name} = {value}",normal,base=i)
        shader=root/"color.glsl"
        shader.write_text("void mainImage(out vec4 c,in vec2 f){c=texture(iChannel0,f/iResolution.xy);c.rgb=1.-c.rgb;}")
        add("custom-shader",f"custom-shader = {shader}",normal)
    elif group=="cursor":
        text="V7 != ===\x1b[?25h\x1b[1;4H"
        batch(text,"",{"cursor-style":"bar","cursor-opacity":"0.2","cursor-text":"00ff00",
            "font-shaping-break":"no-cursor","adjust-cursor-height":"-7"})
        batch(text,"cursor-style = bar",{"adjust-cursor-thickness":"5"})
    elif group=="style":
        batch(styles,"font-family = Menlo",{"font-style"+suffix:style for suffix,style in (
            ("","Bold"),("-bold","Regular"),("-italic","Regular"),("-bold-italic","Regular"))})
    assert cases
    return cases

# Only fixture bytes produced by known commands in the temporary home are read.
cold={}
def validate(project,cases,output):
    frames={}
    lines = output.splitlines()
    for line in lines:
        if line.startswith("Runtime blocked "):
            match = re.fullmatch(
                r"Runtime blocked i=(\d+) step=\d+ key_target=(?:true|false) marker=(?:true|false)", line)
            if not match or int(match[1]) >= len(cases):
                return ["invalid runtime timeout record"]
            return [f"{cases[int(match[1])][0]}: {line}"]
        if not line.startswith("Runtime sample "):
            continue
        match = re.fullmatch(r"Runtime sample i=(\d+) step=(\d+) data=(\[.*?\]) grid=(\[.*?\])", line)
        if not match:
            return ["malformed runtime sample"]
        index, step, values, grid = match.groups()
        row = frames.setdefault(int(index), {})
        if int(step) in row:
            return [f"duplicate runtime sample i={index} step={step}"]
        try:
            sample, metrics = json.loads(values), json.loads(grid)
        except ValueError:
            return [f"invalid runtime sample i={index} step={step}"]
        if len(sample) != 12 or len(metrics) != 4 or not all(type(v) is int for v in sample + metrics):
            return [f"invalid runtime sample shape i={index} step={step}"]
        row[int(step)] = sample + metrics
    # Report failed configurations through check.py's normal failure path.
    # The app is already closed and its processes were checked. Subsequent
    # independent groups can still run and the suite must still fail.
    for i, (name, _) in enumerate(cases):
        steps = sorted(frames.get(i, {}))
        if steps != [1, 2, 3, 4]:
            return [f"incomplete runtime frames for {name} i={i} steps={steps}"]
    if set(frames) != set(range(len(cases))):
        return ["unexpected runtime profile"]
    completions = [line for line in lines if line.startswith("Runtime profiles complete")]
    if completions != [f"Runtime profiles complete count={len(cases)}"]:
        return ["missing or duplicate runtime completion"]
    rgb=b"\x1b]10;rgb:eeee/eeee/eeee\x07"
    titles={"title-report": b"\x1b]lCaseTitle\x1b\\", "title": b"\x1b]lFixedTitle\x1b\\"}
    responses={
        "enquiry-response":b"ready"+rgb,"osc-color-report-format":b"\x1b]10;rgb:ee/ee/ee\x07",
        "vt-xt-checksum-report":rgb+b"\x1bP7!~FF73\x1b\\",
        "vt-xt-checksum-extension":rgb+b"\x1bP7!~008D\x1b\\",
        "key":b"a","vt-kam-allowed":b"","mouse-hide-while-typing":b"a",
        "clipboard-write-limit-bytes":b"\x1b]5522;type=write:status=EFBIG\x1b\\",
        "large":b"\x1b]5522;type=write:status=DONE\x1b\\",
        "refuse":b"","clipboard-read":b"\x1b]52;c;VjdDTElQ\x1b\\",
        "ignore":b"","right-click-action":b"V7CLIP","middle-click-action":b"V7CLIP",
        "mouse-reporting":b"","bypass":b"","config-file":b"nested",
        "control":b"\x01","key-remap":b"a","option":"å".encode(),"macos-option-as-alt":b"\x1ba",
        "tail":b"a","scroll-to-bottom":b"a","protected":b"","clipboard-paste-protection":b"line1\rline2",
        "bracket":b"\x1b[200~line1\nline2\x1b[201~","clipboard-paste-bracketed-safe":b"",
        "kitty":b"\x1b_Gi=75;OK\x1b\\","image-storage-limit":b"","stationary":b"",
        "none":b"cursor:steady,path,title/0\n","shell-integration":b"cursor:steady,path,title/1\n",
        "shell-integration-features":b"cursor:steady,path/1\n",
    }
    clip={"clear":[0,0],"copy-on-select":[7,3],"clipboard-codepoint-map":[7,5],
        "trim":[7,3],"clipboard-trim-trailing-spaces":[10,11],"denied":[10,11],
        "clipboard-write-limit-bytes":[10,11],"large":[8,0],"clipboard-write":[6,1],
        "word":[10,1],"selection-word-chars":[1,0]}
    offsets={"single":1,"mouse-scroll-multiplier":5,"tail":0,"scroll-to-bottom":3}
    failures=[]
    for i,(name,base) in enumerate(cases):
        current=frames[i][4]
        stable=current==frames[i][3]
        same=base is not None and current[0]==frames[base][4][0]
        out=project/".runtime"/f"{i}.out"
        reply=out.read_bytes() if out.is_file() else None
        if reply:
            print("Reply",name,repr(reply[:180]),flush=True)
        first=frames[i][1]
        result=stable and (base is None or same==(name=="same"))
        if name in ("language","window-show-tab-bar","window-titlebar-background","window-titlebar-foreground","app-notifications"):
            result=stable and current==frames[base][4]
        if name=="initial-command":
            first_log=project/".runtime"/"first"
            result &= first_log.is_file() and first_log.read_bytes()==b"startup\n"
        if name in ("enabled","disabled","blur8","blur24"):
            section=output.split(f"Runtime start i={i}\n",1)[1].split("Runtime start i=",1)[0]
            if name=="enabled":
                result &= "QA display link created" in section and "QA page compressed bytes=" in section
            elif name=="disabled":
                result &= "QA display link skipped" in section and "QA compression disabled" in section and "QA page compressed" not in section
            else:
                result &= f"QA blur radius={name[4:]} status=0" in section
        if name in responses:
            result &= reply==responses[name]
        if name in titles:
            # CSI 21 t is answered via the surface, OSC 10 directly by the
            # stream handler. Require both complete replies exactly once.
            title = titles[name]
            result &= reply in (rgb + title, title + rgb)
        if name=="base" and cases[1][0]=="title-report":
            result &= reply==rgb
        if name in clip:
            result &= current[5:7]==clip[name]
        if name in offsets:
            result &= current[10]==offsets[name]
            if name in ("tail","scroll-to-bottom"):
                result &= frames[i][2][10]>0
        if name in ("nofocus","focus-follows-mouse"):
            result &= bool(first[11]&8)==(name!="nofocus")
        if name in ("keybind","restore"):
            result &= bool(current[11]&2)==(name=="keybind")
        if name in ("protected","clipboard-paste-protection","bracket","clipboard-paste-bracketed-safe"):
            result &= bool(first[11]&4)==(name in ("protected","clipboard-paste-bracketed-safe"))
        if name in ("off","desktop-notifications"):
            result &= bool(current[11]&1)==(name!="off")
        if name in ("bell","bell-audio-path","bell-audio-volume"):
            expected=("0.100 volume=0.20","0.200 volume=0.20","0.200 volume=0.70")[i]
            result &= "Runtime bell loaded=1 duration="+expected in output and bool(current[7]&8)
        if name in ("window-width","window-height"):
            axis=int(name=="window-height")
            origin=frames[0][4]
            result &= current[8+axis]>origin[8+axis]>0 and current[9-axis]==origin[9-axis]>0
        if name in ("repeat","click-repeat-interval"):
            result &= (current[0]==frames[0][4][0])==(name!="repeat")
        if name in ("key","mouse-hide-while-typing"):
            result &= bool(current[7]&1)==(name!="key")
        if name in ("click","mouse-shift-capture"):
            button=b"0" if name=="click" else b"4"
            result &= bool(re.fullmatch(rb"\x1b\[<"+button+rb";(\d+);1M\x1b\[<"+button+rb";\1;1m",reply or b""))
        if name=="cursor-click-to-move":
            result &= bool(re.fullmatch(rb"(?:\x1b\[D)+",reply or b""))
        if name in ("cursor-style-blink","custom-shader-animation"):
            result=len({f[0] for f in frames[i].values()})>=2
            if name=="custom-shader-animation":
                result &= current[0]!=frames[i][3][0]
        if name=="steady":
            result &= len({f[0] for f in frames[i].values()})==1
        if name in ("synthetic","plain"):
            cold[name]=(frames[0][4][0],current[0])
            if name=="plain":
                result &= ("synthetic" in cold and cold["plain"][0]==cold["synthetic"][0]
                           and cold["plain"][1]!=cold["synthetic"][1])
        if not result:
            failures.append(name)
        print("Observed",name,"OK" if result else "UNRESOLVED",current,flush=True)
    return failures

