# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func next_key ((issued : 1))
   (seq
      (seq
         (annot "location" "(8:4 8:31)")
         (annot "@" " requires 0 <= issued "))
      (seq
         (annot "location" "(9:4 9:45)")
         (annot "@" " ensures retval == 1 || retval == 2 "))
      (seq
         (annot "location" "(10:8 18:12)")
         (dec (1 local k := (Const 0x2))
            (seq
               (seq
                  (annot "location" "(11:7 UNKNOWN)")
                  (if (Equal (Var local issued) (Const 0x0))
                     (seq
                        (annot "location" "(12:8 12:12)")
                        (local k := (Const 0x1)))
                     (seq
                        (annot "location" "(14:11 UNKNOWN)")
                        (if (Equal (Var local issued) (Const 0x2))
                           (seq
                              (annot "location" "(15:12 15:16)")
                              (local k := (Const 0x1)))
                           (seq
                              (annot "location" "(UNKNOWN UNKNOWN)")
                              skip)))))
               (seq
                  (annot "location" "(18:11 18:12)")
                  (return (Var local k))))))))

(1 func write_command ((k : 1))
   (seq
      (seq
         (annot "location" "(21:4 21:36)")
         (annot "@" " requires k == 1 || k == 2 "))
      (seq
         (annot "location" "(22:4 22:35)")
         (annot "@" " requires acc(gv.cmd_val) "))
      (seq
         (annot "location" "(23:4 23:34)")
         (annot "@" " ensures acc(gv.cmd_val) "))
      (seq
         (annot "location" "(24:4 24:34)")
         (annot "@" " ensures gv.cmd_val == k "))
      (seq
         (annot "location" "(25:8 25:18)")
         (shared_mem_store word (Const 0x2002000) (Var local k)))
      (seq
         (annot "location" "(26:11 26:12)")
         (return (Const 0x0)))))

(1 func read_command ()
   (seq
      (seq
         (annot "location" "(29:4 29:40)")
         (annot "@" " requires acc(gv.cmd_val, 1/2) "))
      (seq
         (annot "location" "(30:4 30:39)")
         (annot "@" " ensures acc(gv.cmd_val, 1/2) "))
      (seq
         (annot "location" "(31:4 31:39)")
         (annot "@" " ensures retval == gv.cmd_val "))
      (seq
         (annot "location" "(32:8 34:12)")
         (dec (1 local c := (Const 0x0))
            (seq
               (seq
                  (annot "location" "(33:8 33:18)")
                  (shared_mem_load word local c (Const 0x2002000)))
               (seq
                  (annot "location" "(34:11 34:12)")
                  (return (Var local c))))))))

(1 func act ((c : 1))
   (seq
      (seq
         (annot "location" "(37:4 37:36)")
         (annot "@" " requires c == 1 || c == 2 "))
      (seq
         (annot "location" "(38:4 38:33)")
         (annot "@" " requires acc(gv.acted) "))
      (seq
         (annot "location" "(39:4 39:32)")
         (annot "@" " ensures acc(gv.acted) "))
      (seq
         (annot "location" "(40:4 40:32)")
         (annot "@" " ensures gv.acted == c "))
      (seq
         (annot "location" "(41:4 41:15)")
         (ext_call act (Const 0x0) (Const 0x0) (Const 0x0) (Var local c)))
      (seq
         (annot "location" "(42:11 42:12)")
         (return (Const 0x0)))))

