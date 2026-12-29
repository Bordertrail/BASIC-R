#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
static NSArray<NSString *> *wbAvailable(NSPasteboard *pb){
    // Only inspect declared types. Asking a lazy pasteboard for data here
    // would materialize clipboard contents during an OSC 5522 type query.
    NSMutableOrderedSet *result=[NSMutableOrderedSet orderedSet];
    NSArray *types=pb.types;
    if([types containsObject:NSPasteboardTypeFileURL]){
        [result addObject:@"text/plain"];
        [result addObject:@"text/uri-list"];
    }
    for(NSString *type in types){
        NSString *mime=[UTType typeWithIdentifier:type].preferredMIMEType;
        if([mime isEqual:@"text/plain;charset=utf-8"]||[type isEqual:NSPasteboardTypeString])mime=@"text/plain";
        if([mime isEqual:@"text/plain"]){
            if(![result containsObject:mime])[result insertObject:mime atIndex:0];
        }else if(mime)[result addObject:mime];
    }
    return result.array;
}

static NSString *wbEscapeShellPath(NSString *path){
    if(!path.isAbsolutePath || [path rangeOfCharacterFromSet:NSCharacterSet.newlineCharacterSet].location!=NSNotFound)return nil;
    NSCharacterSet *special=[NSCharacterSet characterSetWithCharactersInString:@"\\ ()[]{}<>\"'`!#$&;|*?\t"];
    NSMutableString *escaped=[path mutableCopy];
    for(NSInteger i=(NSInteger)path.length-1;i>=0;i--){
        if([special characterIsMember:[path characterAtIndex:i]])[escaped insertString:@"\\" atIndex:i];
    }
    return escaped;
}
static NSString *wbPasteText(NSPasteboard *pb,BOOL uris){
    NSMutableArray *items=[NSMutableArray array];
    for(NSPasteboardItem *item in pb.pasteboardItems){
        id data=[item propertyListForType:NSPasteboardTypeFileURL];
        NSURL *url=data?[[NSURL alloc] initWithPasteboardPropertyList:data ofType:NSPasteboardTypeFileURL]:nil;
        if(url.isFileURL){
            if(uris){[items addObject:[url.absoluteString stringByAppendingString:@"\r\n"]];continue;}
            NSString *escaped=wbEscapeShellPath(url.path);
            if(!escaped)return nil;
            [items addObject:escaped];
        }else if(!uris){
            NSString *text=[item stringForType:NSPasteboardTypeString];
            if(text)[items addObject:text];
        }
    }
    return items.count?[items componentsJoinedByString:uris?@"":@" "]:nil;
}
