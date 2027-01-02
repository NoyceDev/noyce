// A small real window with ordinary controls, for the desktop backend tests on a Mac.
// Run with: osascript -l JavaScript macos-fixture.js [small|big]
ObjC.import('Cocoa');

function run(argv) {
  const big = argv[0] === 'big';
  const app = $.NSApplication.sharedApplication;
  app.setActivationPolicy($.NSApplicationActivationPolicyRegular);

  const mask = $.NSWindowStyleMaskTitled | $.NSWindowStyleMaskClosable | $.NSWindowStyleMaskMiniaturizable;
  const window = $.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer(
    $.NSMakeRect(200, 200, 480, 400), mask, $.NSBackingStoreBuffered, false);
  window.title = 'Noyce Desktop Fixture';
  window.releasedWhenClosed = false;
  const add = (view, x, y, w, h) => {
    view.setFrame($.NSMakeRect(x, y, w, h));
    window.contentView.addSubview(view);
    return view;
  };
  const label = (text, x, y, w, h) => add($.NSTextField.labelWithString(text), x, y, w, h);

  let clicks = 0;
  const count = label('Saved 0 times', 120, 350, 200, 24);
  const check = $.NSButton.alloc.init;

  ObjC.registerSubclass({
    name: 'NoyceFixtureTarget',
    superclass: 'NSObject',
    methods: {
      'save:': {
        types: ['void', ['id']],
        implementation: () => { clicks += 1; count.stringValue = `Saved ${clicks} times`; },
      },
      // Ticks the checkbox by itself a moment later, as an app that changes on its own.
      'later:': {
        types: ['void', ['id']],
        implementation: () => {
          $.NSTimer.scheduledTimerWithTimeIntervalTargetSelectorUserInfoRepeats(
            0.5, target, 'tick:', $(), false);
        },
      },
      'tick:': { types: ['void', ['id']], implementation: () => { check.state = 1; } },
      'pick:': { types: ['void', ['id']], implementation: () => {} },
      // Stops answering for a while.
      'hang:': {
        types: ['void', ['id']],
        implementation: () => { $.NSThread.sleepForTimeInterval(6); },
      },
    },
  });
  const target = $.NoyceFixtureTarget.alloc.init;
  const button = (title, action, x, y) => {
    const view = $.NSButton.buttonWithTitleTargetAction(title, target, action);
    return add(view, x, y, 100, 28);
  };
  button('Save', 'save:', 12, 346);
  button('Tick later', 'later:', 12, 20);
  button('Hang', 'hang:', 120, 20);

  const proxy = add($.NSTextField.alloc.init, 120, 300, 300, 24);
  proxy.setAccessibilityLabel('Proxy address');
  const password = add($.NSSecureTextField.alloc.init, 120, 260, 300, 24);
  password.setAccessibilityLabel('Password');
  password.stringValue = 'hunter2';

  check.setButtonType($.NSButtonTypeSwitch);
  check.title = 'Use a proxy server';
  add(check, 12, 220, 300, 24);

  const mode = $.NSPopUpButton.alloc.initWithFramePullsDown($.NSMakeRect(0, 0, 10, 10), false);
  mode.addItemWithTitle('Auto');
  mode.addItemWithTitle('Manual');
  mode.setAccessibilityLabel('Mode');
  add(mode, 120, 180, 160, 26);

  // Buttons of one action and one parent are a group: choosing one clears the other.
  for (const [at, name] of ['Home', 'Work'].entries()) {
    const radio = $.NSButton.radioButtonWithTitleTargetAction(name, target, 'pick:');
    add(radio, 12 + at * 100, 140, 90, 24);
  }

  if (big) {
    for (let at = 0; at < 3000; at += 1) label(`Row ${at}`, 300, 20, 100, 16);
  }

  window.makeKeyAndOrderFront($());
  app.activateIgnoringOtherApps(true);
  app.run;
}
