"""The Qt window the Linux desktop tests use, through PyQt5: a menu, a button, a text field, a
secure field, a check box, a dropdown and a slider. Qt describes its controls in its own way,
and only when it is asked to. The window is a plain widget, which Qt does not call a window.

It speaks as the GTK window does: commands come on stdin, one per line; every answer is a line
on stdout.
"""

import os
import queue
import sys
import threading

from PyQt5.QtCore import Qt, QTimer
from PyQt5.QtWidgets import (
    QApplication,
    QCheckBox,
    QComboBox,
    QLabel,
    QLineEdit,
    QMenuBar,
    QPushButton,
    QSlider,
    QVBoxLayout,
    QWidget,
)

app = QApplication(sys.argv[:1])
app.setApplicationName("qt-fixture")
window = QWidget()
window.setWindowTitle("Noyce Qt Fixture")
window.resize(460, 340)
box = QVBoxLayout(window)
bar = QMenuBar()
box.setMenuBar(bar)

clicks = 0


def clicked():
    global clicks
    clicks += 1


save = QPushButton("Save")
save.clicked.connect(clicked)
proxy = QLineEdit()
proxy.setAccessibleName("Proxy address")
password = QLineEdit()
password.setAccessibleName("Password")
password.setEchoMode(QLineEdit.Password)
password.setText("hunter2")
check = QCheckBox("Use a proxy server")
# Qt names a dropdown after what is chosen in it; the label beside it says what it is for.
mode_label = QLabel("Mode")
mode = QComboBox()
mode.addItems(["Auto", "Manual"])
mode_label.setBuddy(mode)
volume = QSlider(Qt.Horizontal)
volume.setRange(0, 100)
volume.setAccessibleName("Volume")
for widget in (save, proxy, password, check, mode_label, mode, volume):
    box.addWidget(widget)
box.addStretch()
bar.addMenu("File").addAction("Clear").triggered.connect(proxy.clear)
window.show()

commands = queue.Queue()


def listen():
    for line in sys.stdin:
        commands.put(line.strip())
    commands.put("quit")


def say(text):
    sys.stdout.write(text + "\n")
    sys.stdout.flush()


def tick():
    while True:
        try:
            word, _, rest = commands.get_nowait().partition(" ")
        except queue.Empty:
            return
        if word == "quit":
            sys.stdout.flush()
            os._exit(0)
        elif word == "check":
            check.setChecked(bool(int(rest)))
        elif word == "focus":
            {"proxy": proxy, "password": password, "save": save}[rest].setFocus()
        elif word == "mode":
            mode.setCurrentIndex(int(rest))
        # The same line as the GTK window. Nothing scrolls here: the third number is the slider.
        say(
            "state %d|%d|%d|%s|%s"
            % (
                clicks,
                int(check.isChecked()),
                volume.value(),
                password.text(),
                proxy.text(),
            )
        )


threading.Thread(target=listen, daemon=True).start()
timer = QTimer()
timer.timeout.connect(tick)
timer.start(10)
say("ready")
app.exec_()
