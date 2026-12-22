#import <AppKit/AppKit.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <ImageIO/ImageIO.h>
#import <CoreText/CoreText.h>

static NSWindow *window;
static NSMutableArray *events;
static CGContextRef canvas;
static CGImageRef face, screen;
static CGRect display;
static double scale;
static NSMutableArray *accessible;

static NSString *text(const uint8_t *bytes, size_t size) {
    if (!size) return @"";
    return [[NSString alloc] initWithBytes:bytes length:size encoding:NSUTF8StringEncoding] ?: @"";
}

static void post(int kind, double x, double y, double delta, NSString *string) {
    if (kind == 4 && [events.lastObject[0] intValue] == 4) [events removeLastObject];
    [events addObject:@[@(kind), @(x), @(y), @(delta), string ?: @""]];
}

static void image(CGContextRef ctx, CGImageRef source, CGRect rect) {
    if (!source || CGRectIsEmpty(rect)) return;
    CGContextSaveGState(ctx);
    CGContextTranslateCTM(ctx, CGRectGetMinX(rect), CGRectGetMaxY(rect));
    CGContextScaleCTM(ctx, 1, -1);
    CGContextSetInterpolationQuality(ctx, kCGInterpolationNone);
    CGContextDrawImage(ctx, CGRectMake(0, 0, rect.size.width, rect.size.height), source);
    CGContextRestoreGState(ctx);
}

@interface Control : NSAccessibilityElement
@property(nonatomic) NSInteger action;
@end
@implementation Control
- (BOOL)accessibilityPerformPress {
    post(13, self.action, 0, 0, nil);
    return YES;
}
@end

@interface PanelView : NSView <NSWindowDelegate, NSApplicationDelegate>
@end
@implementation PanelView
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)isOpaque { return YES; }
- (void)drawRect:(NSRect)dirtyRect {
    CGContextRef ctx = NSGraphicsContext.currentContext.CGContext;
    [[NSColor colorWithWhite:0.13 alpha:1] setFill];
    NSRectFill(dirtyRect);
    image(ctx, face, self.bounds);
    image(ctx, screen, display);
}
- (void)windowDidResize:(NSNotification *)notification { post(1, self.bounds.size.width, self.bounds.size.height, 0, nil); }
- (void)windowDidChangeBackingProperties:(NSNotification *)notification { [self windowDidResize:notification]; }
- (void)windowDidResignKey:(NSNotification *)notification { post(10, 0, 0, 0, nil); }
- (BOOL)windowShouldClose:(NSWindow *)sender { post(9, 0, 0, 0, nil); return NO; }
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication *)sender { post(9, 0, 0, 0, nil); return NSTerminateCancel; }
- (void)application:(NSApplication *)sender openFiles:(NSArray<NSString *> *)files {
    for (NSString *path in files) post(8, 0, 0, 0, path);
    [sender replyToOpenOrPrint:NSApplicationDelegateReplySuccess];
}
- (void)mouse:(NSEvent *)event kind:(int)kind {
    NSPoint p = [self convertPoint:event.locationInWindow fromView:nil];
    post(kind, p.x, p.y, kind == 5 ? event.scrollingDeltaY * (event.hasPreciseScrollingDeltas ? 1 : 12) : 0, nil);
}
- (void)mouseDown:(NSEvent *)event { [self mouse:event kind:2]; }
- (void)mouseUp:(NSEvent *)event { [self mouse:event kind:3]; }
- (void)mouseMoved:(NSEvent *)event { [self mouse:event kind:4]; }
- (void)mouseDragged:(NSEvent *)event { [self mouse:event kind:4]; }
- (void)scrollWheel:(NSEvent *)event { [self mouse:event kind:5]; }
- (void)keyboard:(NSEvent *)event kind:(int)kind {
    NSString *key = event.charactersIgnoringModifiers ?: @"";
    switch (event.keyCode) {
        case 53: key = @"Escape"; break;
        case 51: key = @"Backspace"; break;
        case 36: key = @"Return"; break;
        case 48: key = @"Tab"; break;
        case 126: key = @"Up"; break;
        case 125: key = @"Down"; break;
    }
    BOOL command = (event.modifierFlags & NSEventModifierFlagCommand) != 0;
    if (kind == 6 && (event.modifierFlags & (NSEventModifierFlagControl | NSEventModifierFlagOption))) return;
    if (command && [key.lowercaseString isEqual:@"v"] && kind == 6) {
        post(12, 0, 0, 0, [NSPasteboard.generalPasteboard stringForType:NSPasteboardTypeString]);
    } else {
        post(kind, command, event.isARepeat, event.keyCode, key);
    }
}
- (void)keyDown:(NSEvent *)event { [self keyboard:event kind:6]; }
- (void)keyUp:(NSEvent *)event { [self keyboard:event kind:7]; }
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)info { return NSDragOperationCopy; }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)info {
    NSArray *files = [info.draggingPasteboard readObjectsForClasses:@[[NSURL class]] options:@{NSPasteboardURLReadingFileURLsOnlyKey:@YES}];
    for (NSURL *url in files) post(8, 0, 0, 0, url.path);
    return files.count != 0;
}
- (void)requestQuit:(id)sender { post(9, 0, 0, 0, nil); }
- (void)importFile:(id)sender { post(11, 0, 0, 0, nil); }
@end

static PanelView *view;

void fm1_window(double width, double height) {
    @autoreleasepool {
        [NSApplication sharedApplication];
        [NSApp setActivationPolicy:NSApplicationActivationPolicyRegular];
        events = [NSMutableArray new];
        NSRect bounds = NSMakeRect(0, 0, width, height);
        view = [[PanelView alloc] initWithFrame:bounds];
        NSApp.delegate = view;
        window = [[NSWindow alloc] initWithContentRect:bounds styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable | NSWindowStyleMaskFullSizeContentView backing:NSBackingStoreBuffered defer:NO];
        window.releasedWhenClosed = NO;
        window.minSize = NSMakeSize(900, 600);
        window.title = @"FM-1 Desktop";
        window.titleVisibility = NSWindowTitleHidden;
        window.titlebarAppearsTransparent = YES;
        window.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
        window.contentView = view;
        window.delegate = view;
        window.acceptsMouseMovedEvents = YES;
        [view registerForDraggedTypes:@[NSPasteboardTypeFileURL]];
        [view setAccessibilityRole:NSAccessibilityGroupRole];
        NSMenu *bar = [NSMenu new];
        NSMenu *app = [NSMenu new];
        [bar addItemWithTitle:@"" action:nil keyEquivalent:@""].submenu = app;
        [app addItemWithTitle:@"Import firmware…" action:@selector(importFile:) keyEquivalent:@"o"].target = view;
        [app addItem:[NSMenuItem separatorItem]];
        [app addItemWithTitle:@"Hide FM-1 Desktop" action:@selector(hide:) keyEquivalent:@"h"];
        [app addItemWithTitle:@"Minimize" action:@selector(performMiniaturize:) keyEquivalent:@"m"];
        [app addItemWithTitle:@"Close" action:@selector(performClose:) keyEquivalent:@"w"];
        [app addItemWithTitle:@"Quit FM-1 Desktop" action:@selector(requestQuit:) keyEquivalent:@"q"].target = view;
        NSApp.mainMenu = bar;
        [NSApp finishLaunching];
        [window center];
        [window makeKeyAndOrderFront:nil];
        [window makeFirstResponder:view];
        [NSApp activate];
        post(1, view.bounds.size.width, view.bounds.size.height, 0, nil);
    }
}

int32_t fm1_event(double *values, size_t count, uint8_t *out, size_t len, double wait) {
    @autoreleasepool {
        if (count < 4) return -1;
        NSDate *until = [NSDate dateWithTimeIntervalSinceNow:wait];
        while (!events.count) {
            NSEvent *next = [NSApp nextEventMatchingMask:NSEventMaskAny untilDate:until inMode:NSDefaultRunLoopMode dequeue:YES];
            if (!next) return 0;
            [NSApp sendEvent:next];
            [NSApp updateWindows];
            if (until.timeIntervalSinceNow <= 0 && !events.count) return 0;
        }
        NSArray *e = events.firstObject;
        [events removeObjectAtIndex:0];
        values[0] = [e[1] doubleValue];
        values[1] = [e[2] doubleValue];
        values[2] = [e[3] doubleValue];
        NSData *data = [e[4] dataUsingEncoding:NSUTF8StringEncoding];
        if (data.length > len) return 0;
        if (data.length) memcpy(out, data.bytes, data.length);
        values[3] = data.length;
        return [e[0] intValue];
    }
}

void fm1_picker(uint8_t folder) {
    @autoreleasepool {
        NSOpenPanel *panel = [NSOpenPanel openPanel];
        panel.canChooseDirectories = folder;
        panel.canChooseFiles = !folder;
        panel.canCreateDirectories = folder;
        panel.allowsMultipleSelection = !folder;
        if (!folder) panel.allowedContentTypes = @[[UTType typeWithFilenameExtension:@"fwsc"] ?: UTTypeData];
        if (panel.runModal == NSModalResponseOK) {
            for (NSURL *url in panel.URLs) post(folder ? 14 : 8, 0, 0, 0, url.path);
        }
    }
}

void fm1_reveal(const uint8_t *path, size_t n, uint8_t link) {
    @autoreleasepool {
        NSString *s = text(path, n);
        if (link) {
            NSURL *url = [NSURL URLWithString:s];
            if ([url.scheme isEqualToString:@"https"] && url.host.length) [NSWorkspace.sharedWorkspace openURL:url];
        } else if (s.length) {
            [NSWorkspace.sharedWorkspace activateFileViewerSelectingURLs:@[[NSURL fileURLWithPath:s]]];
        }
    }
}

void fm1_access(double x, double y, double w, double h, const uint8_t *name, size_t n, int32_t index) {
    if (!view) return;
    @autoreleasepool {
        NSRect frame = [window convertRectToScreen:[view convertRect:NSMakeRect(x, y, w, h) toView:nil]];
        Control *item = [Control new];
        [item setAccessibilityRole:NSAccessibilityButtonRole];
        [item setAccessibilityFrame:frame];
        [item setAccessibilityLabel:text(name,n)];
        [item setAccessibilityParent:view];
        item.action = index;
        [accessible addObject:item];
    }
}

static void color(uint32_t rgb, double alpha, CGFloat *out) {
    out[0] = ((rgb >> 16) & 255) / 255.;
    out[1] = ((rgb >> 8) & 255) / 255.;
    out[2] = (rgb & 255) / 255.;
    out[3] = alpha;
}

int32_t fm1_begin(double width, double height, double density) {
    @autoreleasepool {
        if (width <= 0 || height <= 0 || width > 8192 || height > 8192 || canvas) return 0;
        scale = window ? window.backingScaleFactor : density;
        CGColorSpaceRef cs = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        canvas = CGBitmapContextCreate(NULL, ceil(width*scale), ceil(height*scale), 8, 0, cs, kCGImageAlphaPremultipliedLast);
        CGColorSpaceRelease(cs);
        if (!canvas) return 0;
        CGContextTranslateCTM(canvas, 0, height*scale);
        CGContextScaleCTM(canvas, scale, -scale);
        display = CGRectZero;
        accessible = [NSMutableArray new];
        return 1;
    }
}

void fm1_rect(double x, double y, double w, double h, double radius, uint32_t top, uint32_t bottom, double opacity, double stroke) {
    if (!canvas || w <= 0 || h <= 0) return;
    CGRect r = CGRectMake(x,y,w,h);
    radius = fmin(radius, fmin(w,h)/2);
    CGPathRef path = CGPathCreateWithRoundedRect(r, radius, radius, NULL);
    CGContextSaveGState(canvas);
    CGContextAddPath(canvas, path);
    CGFloat components[8];
    color(top, opacity, components);
    if (stroke > 0) {
        CGContextSetRGBStrokeColor(canvas, components[0], components[1], components[2], opacity);
        CGContextSetLineWidth(canvas, stroke);
        CGContextStrokePath(canvas);
    } else if (top == bottom) {
        CGContextSetRGBFillColor(canvas, components[0], components[1], components[2], opacity);
        CGContextFillPath(canvas);
    } else {
        color(bottom, opacity, components+4);
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGGradientRef gradient = CGGradientCreateWithColorComponents(space, components, NULL, 2);
        CGContextClip(canvas);
        CGContextDrawLinearGradient(canvas, gradient, CGPointMake(x,y), CGPointMake(x+w*0.13,y+h), kCGGradientDrawsBeforeStartLocation | kCGGradientDrawsAfterEndLocation);
        CGGradientRelease(gradient);
        CGColorSpaceRelease(space);
    }
    CGPathRelease(path);
    CGContextRestoreGState(canvas);
}

void fm1_shadow(double x, double y, double blur, double opacity) {
    if (!opacity) { CGContextSetShadowWithColor(canvas, CGSizeZero, 0, NULL); return; }
    CGColorRef c = CGColorCreateGenericRGB(0,0,0,opacity);
    CGContextSetShadowWithColor(canvas, CGSizeMake(x*scale,-y*scale), blur*scale,c);
    CGColorRelease(c);
}

void fm1_line(double x, double y, double x2, double y2, double width, uint32_t rgb, double alpha) {
    CGFloat c[4];
    color(rgb, alpha, c);
    CGContextSetRGBStrokeColor(canvas, c[0], c[1], c[2], alpha);
    CGContextSetLineWidth(canvas, width);
    CGContextSetLineCap(canvas, kCGLineCapRound);
    CGContextMoveToPoint(canvas,x,y);
    CGContextAddLineToPoint(canvas,x2,y2);
    CGContextStrokePath(canvas);
}

static NSDictionary *attributes(double size, double weight, BOOL mono) {
    static NSMutableDictionary<NSNumber *, NSDictionary *> *cache;
    if (!cache) cache = [NSMutableDictionary new];
    size = round(size * 32) / 32;
    NSNumber *key = @(lrint(size * 32) * 1000 + lrint(weight * 100) * 2 + mono);
    NSDictionary *attrs = cache[key];
    if (attrs) return attrs;
    if (cache.count >= 256) [cache removeAllObjects];
    CTFontRef base = CTFontCreateUIFontForLanguage(mono ? kCTFontUIFontUserFixedPitch : kCTFontUIFontSystem, size, NULL);
    NSDictionary *traits = @{(__bridge NSString *)kCTFontWeightTrait: @(weight)};
    NSDictionary *style = @{(__bridge NSString *)kCTFontTraitsAttribute: traits};
    CTFontDescriptorRef descriptor = CTFontDescriptorCreateWithAttributes((__bridge CFDictionaryRef)style);
    CTFontRef font = CTFontCreateCopyWithAttributes(base, size, NULL, descriptor);
    CFRelease(base);
    CFRelease(descriptor);
    attrs = @{(__bridge NSString *)kCTFontAttributeName: CFBridgingRelease(font),
              (__bridge NSString *)kCTForegroundColorFromContextAttributeName: @YES};
    cache[key] = attrs;
    return attrs;
}

static void startText(double x, double y, double w, double h, uint32_t rgb) {
    CGFloat c[4];
    color(rgb, 1, c);
    CGContextSaveGState(canvas);
    CGContextClipToRect(canvas, CGRectMake(x, y, w, h));
    CGContextSetRGBFillColor(canvas, c[0], c[1], c[2], 1);
    CGContextTranslateCTM(canvas, x, y + h);
    CGContextScaleCTM(canvas, 1, -1);
    CGContextSetTextMatrix(canvas, CGAffineTransformIdentity);
    CGContextSetTextPosition(canvas, 0, 0);
}

static CTLineRef textLine(NSString *value, NSDictionary *style) {
    CFAttributedStringRef str = CFAttributedStringCreate(NULL, (__bridge CFStringRef)value, (__bridge CFDictionaryRef)style);
    CTLineRef line = CTLineCreateWithAttributedString(str);
    CFRelease(str);
    return line;
}

void fm1_label(double x, double y, double w, double h, const uint8_t *s, size_t n, double size, double weight, uint32_t rgb, uint8_t align, uint8_t mono) {
    if (!n || w <= 0 || h <= 0 || !canvas) return;
    @autoreleasepool {
        NSDictionary *attrs = attributes(size, weight, mono);
        CTLineRef line = textLine(text(s,n), attrs);
        if (CTLineGetTypographicBounds(line, NULL, NULL, NULL) > w) {
            CTLineRef token = textLine(@"…", attrs);
            CTLineRef shortened = CTLineCreateTruncatedLine(line, w, kCTLineTruncationEnd, token);
            CFRelease(token);
            if (shortened) {
                CFRelease(line);
                line = shortened;
            }
        }
        CGFloat ascent, descent;
        double width = CTLineGetTypographicBounds(line, &ascent, &descent, NULL);
        double offset = (w - width) * (align == 1 ? 0.5 : align == 2 ? 1 : 0);
        double baseline = round((y + (h + ascent - descent) * 0.5) * scale) / scale;
        startText(x, y, w, h, rgb);
        CGContextSetTextPosition(canvas, offset, y + h - baseline);
        CTLineDraw(line, canvas);
        CGContextRestoreGState(canvas);
        CFRelease(line);
    }
}

void fm1_paragraph(double x, double y, double w, double h, const uint8_t *s, size_t n, double size, uint32_t rgb) {
    if (!n || w <= 0 || h <= 0 || !canvas) return;
    @autoreleasepool {
        NSDictionary *attrs = attributes(size, 0, NO);
        CFAttributedStringRef str = CFAttributedStringCreate(NULL, (__bridge CFStringRef)text(s,n), (__bridge CFDictionaryRef)attrs);
        CTFramesetterRef setter = CTFramesetterCreateWithAttributedString(str);
        CGPathRef rect = CGPathCreateWithRect(CGRectMake(0, 0, w, h), NULL);
        CTFrameRef frame = CTFramesetterCreateFrame(setter, CFRangeMake(0, 0), rect, NULL);
        startText(x, y, w, h, rgb);
        CTFrameDraw(frame, canvas);
        CGContextRestoreGState(canvas);
        CFRelease(frame);
        CGPathRelease(rect);
        CFRelease(setter);
        CFRelease(str);
    }
}

void fm1_flatten(void) {
    if (canvas) image(canvas, screen, display);
    display = CGRectZero;
}

void fm1_lcd(double x, double y, double w, double h) {
    display = CGRectMake(x,y,w,h);
}

void fm1_pixels(const uint8_t *rgb, size_t len) {
    @autoreleasepool {
        if (screen) { CGImageRelease(screen); screen = NULL; }
        if (len == 240*240*3) {
            CFDataRef data = CFDataCreate(NULL, rgb, len);
            CGDataProviderRef provider = CGDataProviderCreateWithCFData(data);
            CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
            screen = CGImageCreate(240,240,8,24,720,space,(CGBitmapInfo)kCGImageAlphaNone,provider,NULL,false,kCGRenderingIntentDefault);
            CGColorSpaceRelease(space);
            CGDataProviderRelease(provider);
            CFRelease(data);
        }
        [view setNeedsDisplayInRect:display];
        [view displayIfNeeded];
    }
}

int32_t fm1_end(const uint8_t *dest, size_t n) {
    @autoreleasepool {
        if (!canvas) return 0;
        if (n) image(canvas, screen, display);
        if (face) CGImageRelease(face);
        face = CGBitmapContextCreateImage(canvas);
        CGContextRelease(canvas);
        canvas = NULL;
        if (!face) return 0;
        if (n) {
            NSURL *url = [NSURL fileURLWithPath:text(dest, n)];
            CGImageDestinationRef sink = CGImageDestinationCreateWithURL((__bridge CFURLRef)url, CFSTR("public.png"), 1, NULL);
            if (!sink) return 0;
            CGImageDestinationAddImage(sink, face, NULL);
            BOOL ok = CGImageDestinationFinalize(sink);
            CFRelease(sink);
            return ok;
        }
        [view setAccessibilityChildren:accessible];
        [view setNeedsDisplay:YES];
        [view displayIfNeeded];
        return 1;
    }
}
int32_t fm1_install_au(const uint8_t *folder, size_t n) {
    @autoreleasepool {
        NSBundle *app = NSBundle.mainBundle;
        if (![app.bundleIdentifier isEqual:@"io.github.daives01.fm1desktop"]) return 0;
        NSString *component = @"FM-1 Desktop.component";
        NSString *executable = @"Contents/MacOS/FM-1 Desktop";
        NSURL *source = [app.builtInPlugInsURL URLByAppendingPathComponent:component];
        NSURL *binary = [source URLByAppendingPathComponent:executable];
        NSFileManager *fm = NSFileManager.defaultManager;
        if (![fm isExecutableFileAtPath:binary.path]) return -1;
        NSString *root = text(folder,n);
        if (!root.isAbsolutePath) return -1;
        NSURL *dest = [NSURL fileURLWithPath:root isDirectory:YES];
        NSURL *target = [dest URLByAppendingPathComponent:component];
        NSURL *installed = [target URLByAppendingPathComponent:executable];
        BOOL present = [fm fileExistsAtPath:target.path];
        if (present) {
            NSNumber *linked;
            if (![target getResourceValue:&linked forKey:NSURLIsSymbolicLinkKey error:nil] || linked.boolValue) return -1;
            if (![fm isExecutableFileAtPath:installed.path]) return -1;
            if ([fm contentsEqualAtPath:binary.path andPath:installed.path]) return 0;
        }
        if (![fm createDirectoryAtURL:dest withIntermediateDirectories:YES attributes:nil error:nil]) return -1;
        NSURL *stage = [dest URLByAppendingPathComponent:[@".fm1-" stringByAppendingString:NSUUID.UUID.UUIDString]];
        if (![fm copyItemAtURL:source toURL:stage error:nil]) {
            [fm removeItemAtURL:stage error:nil];
            return -1;
        }
        int result = renamex_np(stage.fileSystemRepresentation, target.fileSystemRepresentation, present ? RENAME_SWAP : RENAME_EXCL);
        if (result || present) [fm removeItemAtURL:stage error:nil];
        return result ? -1 : 1;
    }
}
