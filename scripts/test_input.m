// Exercise the native text system without opening a window or changing user settings.
#import <AppKit/AppKit.h>

@interface WBSourceView : NSTextView
@property(nonatomic,strong) NSFont *documentFace;
@end
@implementation WBSourceView
@end

static NSFont *wbInterfaceFont,*wbEditorFont,*wbPaletteFont,*wbTreeFont;
static bool wbLight;
static NSColor *wbBackground,*wbForeground,*wbHint;
static NSColor *wbRGB(uint32_t rgb){
    return [NSColor colorWithSRGBRed:(rgb>>16)/255. green:((rgb>>8)&255)/255. blue:(rgb&255)/255. alpha:1];
}
#include "../native/input.inc"

static BOOL check(BOOL command,NSUInteger action){
    wbInterfaceFont=wbEditorFont=nil;
    wbLight=true;
    wbBackground=NSColor.whiteColor;
    wbForeground=NSColor.blackColor;
    WBInput *field=[[WBInput alloc] initWithFrame:NSMakeRect(0,0,380,30)];
    field.launcherCommand=command;
    field.searchPattern=!command;
    [field applyFont];
    field.placeholderAttributedString=[[NSAttributedString alloc] initWithString:@"提示"];
    field.stringValue=@"甲😀A";
    WBInputText *editor=field.input;
    if(command && ![editor.accessibilityPlaceholderValue isEqual:@"提示"])return NO;
    if(![editor.accessibilityRole isEqual:NSAccessibilityTextFieldRole])return NO;
    field.usesSingleLineMode=NO;
    if(![editor.accessibilityRole isEqual:NSAccessibilityTextAreaRole])return NO;
    editor.wrappingTextField=YES;
    if(![editor.accessibilityRole isEqual:NSAccessibilityTextFieldRole] ||
       editor.textContainer.maximumNumberOfLines==1 || field.usesSingleLineMode)return NO;
    editor.wrappingTextField=NO;
    field.usesSingleLineMode=YES;
    [editor setAccessibilityFocused:YES];
    if(editor.gpuiAccessibilityFocusRequested || editor.window)return NO;
    NSFont *original=editor.font;
    [editor setMarkedText:@"pin" selectedRange:NSMakeRange(3,0) replacementRange:NSMakeRange(NSNotFound,0)];
    NSRange marked=editor.markedRange;
    if(!editor.hasMarkedText || ![editor.string isEqual:@"甲😀Apin"])return NO;
    for(NSNumber *size in @[@17,@21]){
        wbInterfaceFont=[NSFont fontWithName:@"Menlo" size:size.doubleValue];
        wbEditorFont=[NSFont fontWithName:@"Monaco" size:size.doubleValue];
        wbLight=false;
        wbBackground=NSColor.blackColor;
        wbForeground=NSColor.whiteColor;
        wbRefreshInputStyles();
    }
    BOOL preserved=editor.hasMarkedText && NSEqualRanges(marked,editor.markedRange)
        && [editor.string isEqual:@"甲😀Apin"] && [editor.backgroundColor isEqual:NSColor.whiteColor];
    [editor setMarkedText:@"ping" selectedRange:NSMakeRange(4,0) replacementRange:NSMakeRange(NSNotFound,0)];
    preserved=preserved && editor.hasMarkedText && [editor.string isEqual:@"甲😀Aping"]
        && [editor.backgroundColor isEqual:NSColor.whiteColor] && field.fieldFace.pointSize==original.pointSize;
    if(action==0)[editor insertText:@"拼" replacementRange:NSMakeRange(NSNotFound,0)];
    if(action==1)[editor insertText:@"" replacementRange:NSMakeRange(NSNotFound,0)];
    if(action==2)[editor unmarkText];
    NSString *expected=@[@"甲😀A拼",@"甲😀A",@"甲😀Aping"][action];
    BOOL text=!editor.hasMarkedText && [editor.string isEqual:expected]
        && NSEqualRanges(editor.selectedRange,NSMakeRange(expected.length,0));
    NSFont *font=command?wbInterfaceFont:wbEditorFont;
    NSFont *latin=[editor.textStorage attribute:NSFontAttributeName atIndex:3 effectiveRange:NULL];
    NSFont *emoji=[editor.textStorage attribute:NSFontAttributeName atIndex:1 effectiveRange:NULL];
    NSFont *hint=[editor.hint attribute:NSFontAttributeName atIndex:0 effectiveRange:NULL];
    BOOL fonts=[field.fieldFace isEqual:font] && [latin isEqual:font] && [hint isEqual:font]
        && [editor.typingAttributes[NSFontAttributeName] isEqual:font]
        && editor.font.pointSize==font.pointSize && emoji.pointSize==font.pointSize;
    NSColor *fill=command?wbRGB(0x373634):wbBackground;
    NSColor *ink=command?NSColor.labelColor:wbForeground;
    BOOL colors=[editor.backgroundColor isEqual:fill] && [field.backgroundColor isEqual:fill]
        && [editor.insertionPointColor isEqual:ink] && [editor.textColor isEqual:ink];
    fprintf(stderr,"Input command=%d action=%lu preserved=%d text=%d fonts=%d colors=%d size=%.0f->%.0f latin=%s hint=%s\n",
        command,(unsigned long)action,preserved,text,fonts,colors,original.pointSize,editor.font.pointSize,
        latin.fontName.UTF8String,hint.fontName.UTF8String);
    return original && preserved && text && fonts && colors;
}

int main(void){
    @autoreleasepool {
        [NSApplication sharedApplication];
        BOOL valid=YES;
        for(NSUInteger i=0;i<3;i++){
            valid&=check(YES,i);
            valid&=check(NO,i);
        }
        return valid?0:1;
    }
}
