# Two panels: a local project on the left, a host over SFTP on the right.
#
#   just render-screenshots
#
# VHS leaves 25 pixels across and 10 down around the terminal's grid even without padding, and
# render-screenshots crops them: Width and Height are 142 columns of 9 pixels and 36 rows of 20,
# 1278×720, plus those.

Set Shell "bash"
Set FontFamily "SauceCodePro Nerd Font Mono"
Set FontSize 16
Set Width 1303
Set Height 730
Set Padding 0
Set TypingSpeed 60ms

Hide
Type "exec /tmp/noc-demo/bin/noc"
Enter
Sleep 2s
Show

# The right panel goes to prod-web through its location menu, Ctrl+x g l, whose filter takes
# what is typed. The keys stay with the left panel; Ctrl+w l goes to the right one.
Ctrl+X
Type "gl"
Sleep 300ms
Type "prod-web"
Enter
Sleep 2s
Ctrl+W
Type "l"
Down
Down
Ctrl+W
Type "w"
Down
Down
Down
Sleep 500ms
Screenshot "/tmp/noc-demo/screenshots/panels.png"

# Quit with Z Z, so that noc closes its connection to prod-web: there is no F10 to quit with.
Hide
Type "ZZ"
Sleep 1s
