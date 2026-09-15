# initial pancake program

(1 func main () (return (Const 0x0)))

(1 func next_key ((issued : 1))
   (seq
      (seq
         (annot "location" "(5:4 5:31)")
         (annot "@" " requires 0 <= issued "))
      (seq
         (annot "location" "(6:4 6:45)")
         (annot "@" " ensures retval == 1 || retval == 2 "))
      (seq
         (annot "location" "(7:8 15:12)")
         (dec (1 local k := (Const 0x2))
            (seq
               (seq
                  (annot "location" "(8:7 UNKNOWN)")
                  (if (Equal (Var local issued) (Const 0x0))
                     (seq
                        (annot "location" "(9:8 9:12)")
                        (local k := (Const 0x1)))
                     (seq
                        (annot "location" "(11:11 UNKNOWN)")
                        (if (Equal (Var local issued) (Const 0x2))
                           (seq
                              (annot "location" "(12:12 12:16)")
                              (local k := (Const 0x1)))
                           (seq
                              (annot "location" "(UNKNOWN UNKNOWN)")
                              skip)))))
               (seq
                  (annot "location" "(15:11 15:12)")
                  (return (Var local k))))))))

(1 func write_command ((k : 1))
   (seq
      (seq
         (annot "location" "(18:4 18:36)")
         (annot "@" " requires k == 1 || k == 2 "))
      (seq
         (annot "location" "(19:4 19:35)")
         (annot "@" " requires acc(gv.cmd_val) "))
      (seq
         (annot "location" "(20:4 20:34)")
         (annot "@" " ensures acc(gv.cmd_val) "))
      (seq
         (annot "location" "(21:4 21:34)")
         (annot "@" " ensures gv.cmd_val == k "))
      (seq
         (annot "location" "(22:8 22:18)")
         (shared_mem_store word (Const 0x2002000) (Var local k)))
      (seq
         (annot "location" "(23:11 23:12)")
         (return (Const 0x0)))))

(1 func read_command ()
   (seq
      (seq
         (annot "location" "(26:4 26:40)")
         (annot "@" " requires acc(gv.cmd_val, 1/2) "))
      (seq
         (annot "location" "(27:4 27:39)")
         (annot "@" " ensures acc(gv.cmd_val, 1/2) "))
      (seq
         (annot "location" "(28:4 28:39)")
         (annot "@" " ensures retval == gv.cmd_val "))
      (seq
         (annot "location" "(29:8 31:12)")
         (dec (1 local c := (Const 0x0))
            (seq
               (seq
                  (annot "location" "(30:8 30:18)")
                  (shared_mem_load word local c (Const 0x2002000)))
               (seq
                  (annot "location" "(31:11 31:12)")
                  (return (Var local c))))))))

(1 func act ((c : 1))
   (seq
      (seq
         (annot "location" "(34:4 34:36)")
         (annot "@" " requires c == 1 || c == 2 "))
      (seq
         (annot "location" "(35:4 35:15)")
         (ext_call act (Const 0x0) (Const 0x0) (Const 0x0) (Var local c)))
      (seq
         (annot "location" "(36:11 36:12)")
         (return (Const 0x0)))))

