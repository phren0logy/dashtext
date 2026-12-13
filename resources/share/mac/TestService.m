// Compile separately. Never register a provider or use the general pasteboard.
#define SERVICE_TEST
#import "Service.m"
#include <assert.h>

static NSString *selection(void) {
    return [@"--flag '$(ignored)' 📝\r\n  \t\n" stringByPaddingToLength:240000
        withString:@"é\t\n " startingAtIndex:0];
}

int main(int argc, const char **argv) {
    @autoreleasepool {
        if (argc > 1) {
            // Fake CLI: compare bytes and reject extra arguments.
            if (argc != 3) return 1;
            BOOL review = !strcmp(argv[1], "capture") && !strcmp(argv[2], "--stdin");
            BOOL save = !strcmp(argv[1], "new") && !strcmp(argv[2], "--verbatim");
            if (!(review || save)) return 2;
            NSData *actual = [NSFileHandle.fileHandleWithStandardInput readDataToEndOfFile];
            NSString *expected = review ? @"Review 📝\n\n" : selection();
            return [actual isEqual:[expected dataUsingEncoding:NSUTF8StringEncoding]] ? 0 : 3;
        }

        DashtextService *provider = [DashtextService new];
        provider.executable = NSBundle.mainBundle.executableURL;
        NSPasteboard *board = [NSPasteboard pasteboardWithUniqueName];
        NSString *error = nil;
        [provider saveSelection:board userData:nil error:&error];
        assert(error);
        assert([board setString:selection() forType:NSPasteboardTypeString]);
        [provider saveSelection:board userData:nil error:&error];
        assert(!error);
        NSURL *fake = provider.executable;
        provider.executable = [NSURL fileURLWithPath:@"/usr/bin/false"];
        assert([provider send:board review:NO]); // closes a full pipe without reading
        provider.executable = fake;
        [board clearContents];
        assert([board setString:@"Review 📝\n\n" forType:NSPasteboardTypeString]);
        [provider captureSelection:board userData:nil error:&error];
        assert(!error);
        [provider saveSelection:board userData:nil error:&error];
        assert(error); // fake CLI rejects mismatched input
        provider.executable = [NSURL fileURLWithPath:@"/dev/null"];
        assert([provider send:board review:YES]);
        [board releaseGlobally];
        puts("Service tests passed");
    }
    return 0;
}
