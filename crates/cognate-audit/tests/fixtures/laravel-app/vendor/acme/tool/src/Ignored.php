<?php

// The auditor skips vendor/: this exec() must not be counted.
exec('rm -rf /tmp/never');
