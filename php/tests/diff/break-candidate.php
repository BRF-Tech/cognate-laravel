<?php

declare(strict_types=1);

/*
 * Changes one line of a diff-app candidate copy on purpose: note titles are stored in upper
 * case. `cargo cognate diff` must catch it (a false-negative test).
 *
 *   php php/tests/diff/break-candidate.php <candidate app dir>
 */

$file = ($argv[1] ?? '').'/app/Http/Controllers/NoteController.php';
if (! is_file($file) || ! is_file(($argv[1] ?? '').'/.cognate-diff-replay')) {
    fwrite(STDERR, "usage: php php/tests/diff/break-candidate.php <a copy made by cognate-diff copy>\n");
    exit(2);
}
$from = "'title' => trim(\$data['title']), // cognate-diff CI changes this line on purpose";
$to = "'title' => strtoupper(trim(\$data['title'])), // cognate-diff CI changed this line on purpose";
$source = (string) file_get_contents($file);
if (substr_count($source, $from) !== 1) {
    fwrite(STDERR, "the line to change was not found exactly once in {$file}\n");
    exit(1);
}
file_put_contents($file, str_replace($from, $to, $source));
fwrite(STDOUT, "changed {$file}: note titles are now stored in upper case\n");
