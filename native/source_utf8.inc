// Keep the destination in Rust. A partial conversion is not a document:
// never pass truncated UTF-8 or part of a surrogate pair to a grammar.
static size_t wbCopyBoundedUTF8(NSString *text,uint8_t *dest,size_t capacity) {
    CFIndex length=(CFIndex)text.length;
    if(!length)return 0;
    if((size_t)length>capacity)return SIZE_MAX;
    CFIndex bytes=0;
    CFIndex converted=CFStringGetBytes((__bridge CFStringRef)text,CFRangeMake(0,length),
        kCFStringEncodingUTF8,0,false,dest,(CFIndex)capacity,&bytes);
    return converted==length ? (size_t)bytes : SIZE_MAX;
}

// Most edits change the length. Equal-length replacements and undo need an
// exact comparison, including normalization and composed sequences.
static bool wbSourceMatchesText(NSString *text,const uint8_t *expected,size_t size,size_t length) {
    if(text.length!=length)return false;
    uint8_t chunk[8192];
    CFIndex used=0;
    size_t start=0,at=0;
    while(start<length) {
        CFIndex n=CFStringGetBytes((__bridge CFStringRef)text,CFRangeMake(start,length-start),
            kCFStringEncodingUTF8,0,false,chunk,sizeof(chunk),&used);
        if(n<=0 || (size_t)used>size-at || memcmp(expected+at,chunk,used)!=0)return false;
        start+=n;
        at+=used;
    }
    return at==size;
}
