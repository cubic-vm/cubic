.. _first template:

Use a VM Template
=================

A VM template describes a VM instance once, so you can create many VM instances
with the same settings. It holds the image, the size and the commands that
prepare the guest, such as installing your tools. Every VM instance you create
from it starts out the same, and a command line option changes a single detail
where one needs to differ.

In this tutorial you write a VM template for a small Ubuntu machine with Vim,
create two VM instances from it and check that both came out the same.

Write the VM Template
---------------------

Create a file named ``template.toml`` in your current directory with this
content:

.. code-block::

    version = 1

    image = "ubuntu"
    cpus = 2
    memory = "2G"

    run = [
      "sudo apt-get update",
      "sudo apt-get install -y vim"
    ]

Each line sets one thing about the new VM instance:

* ``version`` names the format of the file. It is the only required field.
* ``image`` picks the distribution and optionally its release, such as
  ``ubuntu:26.04``. A plain ``ubuntu`` means the newest LTS release.
* ``cpus`` and ``memory`` set the size. They take the same values as
  ``--cpus`` and ``--memory``.
* ``run`` lists commands the guest runs once on its first boot, as your user.
  Here they install Vim.

Every field you leave out keeps the Cubic default.

Create Two VM Instances
-----------------------

The VM template carries no instance name, so you name each VM instance on the
command line. Create two from the same file:

.. code-block::

    $ cubic create dev-1 --template ./template.toml
    Created dev-1 from ubuntu:26.04
    $ cubic create dev-2 --template ./template.toml
    Created dev-2 from ubuntu:26.04

See What the VM Template Did
----------------------------

.. code-block::

    $ cubic instances
    Name    OS             Arch     vCPUs   Memory      Disk     State
    dev-1   ubuntu:26.04   x86-64       2   2048 M   0/100 G   stopped
    dev-2   ubuntu:26.04   x86-64       2   2048 M   0/100 G   stopped

Both VM instances have two vCPUs and two GiB of memory because the VM template
said so. Without a VM template Cubic would have picked those values from the
resources of your host.

Check That Vim Is Installed
---------------------------

.. code-block::

    $ cubic sh dev-1
    alice@dev-1:~$ vim --version
    VIM - Vi IMproved 9.1
    [...]
    alice@dev-1:~$ exit
    logout

The first ``cubic sh`` takes a little longer, because it waits until the
``run`` commands are finished. Vim is therefore ready when you log in.
``cubic log dev-1`` shows the output of the commands.

Change a Single Detail
----------------------

A command line option beats the VM template. This lets you reuse one file and
change only what needs to differ, such as the number of vCPUs:

.. code-block::

    $ cubic create dev-3 --template ./template.toml --cpus 4
    Created dev-3 from ubuntu:26.04

Clean Up
--------

Deleting a VM instance removes its disk and every file inside it for good. Copy
out anything you want to keep with ``cubic cp`` first. Then delete the three VM
instances:

.. code-block::

    $ cubic delete dev-1 dev-2 dev-3

Cubic asks for confirmation before it deletes anything.

Next Steps
----------

Keep a VM template next to a project or share it with your team, so everyone
starts from the same setup. :ref:`template file` lists every field a VM
template can set.
