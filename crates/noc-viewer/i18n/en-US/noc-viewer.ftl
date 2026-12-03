## The viewer, F3. Prefix: viewer-. As in mc.

# Right of the title: where the screen is, then how far the last line on screen is. Where is
# a pair, written as the app writes every pair, such as 120/4,512: the first line on screen of
# the lines; before the whole file was read, whose lines are not known yet, of
# viewer-lines-unknown, such as 120/?, with how far in bytes; after a jump, as to the end of a
# large file with G, whose lines before were not counted, the byte the first line on screen is
# at, about, of the size of the file, short, with their units, such as 1.5M/4.0M.
viewer-position = { $position } { $percent }%
# The same, once the end of the text shows, with lines known or after a jump.
viewer-position-end = { $position } End
# The same, while the viewer follows the end of the file as it grows, as tail -f and less's F
# do.
viewer-position-follow = { $position } Follow
# In place of the lines of the file in the position, until the whole file was read.
viewer-lines-unknown = ?
# In the middle of the dimmed line across the screen after the last line of the text.
viewer-end = EOF
# The same, where the file goes on past the parts read: scrolling on reads the next one.
viewer-end-more = more below
